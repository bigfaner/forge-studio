#![cfg(test)]

#[cfg(test)]
mod support;

use std::path::{Path, PathBuf};
use std::sync::Arc;

use forge_infra::ports::{CommandRunner, RunError, RunOutput};
use forge_task::claim::ClaimInput;
use forge_task::machines::TaskStatus;
use rmcp::model::InitializeResult;
use rmcp::service::{RoleClient, RoleServer, RunningService, serve_directly};
use serde_json::{Value, json};

use support::{
    TestCanonicalize, TestClock, TestProbe, json_object_after, project_key_of, test_now,
};

type ToolOutcome = Result<String, ToolError>;

#[derive(Debug)]
struct ToolError {
    code: String,
    message: String,
    data: Value,
}

impl std::fmt::Display for ToolError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "[{}] {} ({})", self.code, self.message, self.data)
    }
}

async fn call_tool(session: &TaskSession, name: &str, arguments: Value) -> ToolOutcome {
    assert!(arguments.is_object(), "参数必须是 JSON 对象：{arguments}");
    let params: rmcp::model::CallToolRequestParams =
        serde_json::from_value(json!({ "name": name, "arguments": arguments }))
            .expect("调用参数反序列化失败");
    match session.client.call_tool(params).await {
        Ok(result) => {
            let text = result
                .content
                .first()
                .and_then(|block| block.as_text().map(|t| t.text.clone()))
                .expect("回执应为文本块");
            Ok(text)
        }
        Err(rmcp::service::ServiceError::McpError(err)) => {
            let payload = err.data.unwrap_or(json!({}));
            Err(ToolError {
                code: payload
                    .get("code")
                    .and_then(Value::as_str)
                    .unwrap_or_default()
                    .to_owned(),
                message: err.message.to_string(),
                data: payload.get("data").cloned().unwrap_or(json!({})),
            })
        }
        Err(other) => panic!("未预期的服务错误：{other}"),
    }
}

const DSH_TASK_TOOL_NAMES: [&str; 11] = [
    "add_tasks",
    "update_task",
    "list_tasks",
    "query_task",
    "task_stats",
    "submit_task",
    "review_task_ac",
    "transition_task",
    "requeue_task",
    "record_impl_checkpoint",
    "query_impl_checkpoints",
];

struct GitHashRunner;

impl CommandRunner for GitHashRunner {
    fn run(
        &self,
        program: &str,
        args: &[&str],
        _cwd: Option<&Path>,
    ) -> Result<RunOutput, RunError> {
        if program == "git" && args == ["rev-parse", "HEAD"] {
            return Ok(RunOutput {
                stdout: "abc123base\n".to_owned(),
                stderr: String::new(),
                code: 0,
            });
        }
        Err(RunError {
            message: "unexpected command".to_owned(),
            timed_out: false,
        })
    }
}

struct TaskSession {
    _guard: tempfile::TempDir,
    forge_home: PathBuf,
    project_root: PathBuf,
    client: RunningService<RoleClient, ()>,
    _server: RunningService<RoleServer, forge_mcp::server::ForgeServer>,
}

fn session_with_runner(runner: Arc<dyn CommandRunner>) -> TaskSession {
    let guard = tempfile::tempdir().expect("临时目录创建失败");
    let forge_home = guard.path().join("forge-home");
    let project_root = guard.path().join("project");
    std::fs::create_dir_all(&project_root).expect("项目根创建失败");
    let probe = Arc::new(TestProbe {
        forge_home: forge_home.clone(),
        cwd: project_root.clone(),
    });
    let clock = Arc::new(TestClock);
    forge_spec::service::SpecService::open(&forge_home, clock.as_ref()).expect("预建库失败");
    let deps = forge_mcp::server::ServerDeps {
        expert_probe: support::fixed_expert_probe(&[]),
        probe,
        canonicalize: Arc::new(TestCanonicalize),
        runner,
        clock,
    };
    let service = forge_mcp::server::open_service(&deps).expect("开库失败");
    let ctx = forge_mcp::server::ServerCtx::new(deps, forge_mcp::db::BlockingDb::new(service));
    let server = forge_mcp::server::ForgeServer::new(ctx).expect("服务装配失败");
    let (server_end, client_end) = tokio::io::duplex(64 * 1024);
    let server = serve_directly::<RoleServer, _, _, _, _>(
        server,
        server_end,
        Some(rmcp::ClientHandler::get_info(&())),
    );
    let client = serve_directly::<RoleClient, _, _, _, _>(
        (),
        client_end,
        Some(InitializeResult::default().into()),
    );
    TaskSession {
        _guard: guard,
        forge_home,
        project_root,
        client,
        _server: server,
    }
}

fn session() -> TaskSession {
    session_with_runner(Arc::new(support::TestRunner))
}

fn project_arg(session: &TaskSession) -> Value {
    json!(session.project_root.to_string_lossy())
}

/// hook 并入的会话号（写入工具会话门要求的参数；cwd 缺省走进程 cwd）。
const SESSION_ID: &str = "claude-code:task-tools";

async fn add_tasks(session: &TaskSession, slug: &str, tasks: Value) -> ToolOutcome {
    call_tool(
        session,
        "add_tasks",
        json!({ "slug": slug, "tasks": tasks, "project_path": project_arg(session) }),
    )
    .await
}

fn task_item(local_id: &str, extra: Value) -> Value {
    let mut item = json!({
        "local_id": local_id,
        "title": format!("任务 {local_id}"),
        "expert": "rust-dev",
        "tiers": ["internal-api"],
        "acceptance_criteria": [format!("判据 {local_id} 达成")],
    });
    let extra_map = match extra {
        Value::Object(map) => map,
        other => panic!("extra 必须是 JSON 对象：{other}"),
    };
    for (key, value) in extra_map {
        item[key.as_str()] = value;
    }
    item
}

async fn list_tasks(session: &TaskSession) -> String {
    call_tool(
        session,
        "list_tasks",
        json!({ "project_path": project_arg(session) }),
    )
    .await
    .expect("list_tasks 应成功")
}

async fn task_stats(session: &TaskSession) -> String {
    call_tool(
        session,
        "task_stats",
        json!({ "project_path": project_arg(session) }),
    )
    .await
    .expect("task_stats 应成功")
}

fn claim_fixture(session: &TaskSession, slug: &str, local_id: &str) {
    let mut conn = forge_task::migrations::open_task_db(
        &session.forge_home.join("db").join("forge").join("forge.db"),
        &test_now().format("%Y-%m-%d").to_string(),
    )
    .expect("任务库打开失败");
    forge_task::claim::claim(
        &mut conn,
        &TestClock,
        &ClaimInput {
            project_key: &project_key_of(&session.project_root),
            slug,
            local_id: Some(local_id),
            session_id: "dispatch-session",
            predicate: None,
        },
    )
    .expect("领取夹具失败");
}

#[tokio::test]
async fn task_tool_registry_is_exactly_the_eleven_dsh_names() {
    let session = session();
    let tools = session
        .client
        .list_tools(None)
        .await
        .expect("tools/list 失败");
    let mut names: Vec<&str> = tools.tools.iter().map(|tool| tool.name.as_ref()).collect();
    names.retain(|name| DSH_TASK_TOOL_NAMES.contains(name));
    names.sort_unstable();
    let mut expected = DSH_TASK_TOOL_NAMES.to_vec();
    expected.sort_unstable();
    assert_eq!(names, expected, "任务工具注册表与十一个期望名不一致");
    assert_eq!(
        forge_mcp::tools::TASK_TOOL_NAMES.to_vec(),
        DSH_TASK_TOOL_NAMES.to_vec(),
        "TASK_TOOL_NAMES 常量漂移：须与 dsh 内置工具名逐字一致"
    );
    for banned in ["dispatch", "stop_loop", "task_loop", "run_loop"] {
        assert!(
            !tools.tools.iter().any(|tool| {
                tool.name.as_ref().contains(banned) && tool.name.as_ref() != "stop_task_loop"
            }),
            "工具集不应含 {banned} 类工具"
        );
    }
}

#[tokio::test]
async fn add_tasks_creates_batch_and_rejects_invalid_batch_atomically() {
    let session = session();
    let receipt = add_tasks(
        &session,
        "alpha",
        json!([
            task_item("1", json!({})),
            task_item("2", json!({ "depends_on": ["1"] })),
        ]),
    )
    .await
    .expect("add_tasks 应成功");
    assert!(receipt.contains("✓ 任务已提交：alpha"), "{receipt}");
    assert!(receipt.contains("下一步：派 task-reviewer"), "{receipt}");
    assert!(
        receipt.contains("本地") || receipt.contains("added"),
        "{receipt}"
    );

    let before = task_stats(&session).await;
    let err = add_tasks(
        &session,
        "alpha",
        json!([task_item("1", json!({})), task_item("1", json!({}))]),
    )
    .await
    .expect_err("重复 localId 应整批拒绝");
    assert_eq!(err.code, "ERR_BATCH_INVALID", "{err:?}");
    let errors = err.data["errors"].as_array().expect("应带逐项错误");
    assert!(
        errors.iter().any(|item| item["code"] == "ERR_DUP_LOCAL_ID"),
        "逐项错误缺 ERR_DUP_LOCAL_ID：{err:?}"
    );
    let after = task_stats(&session).await;
    assert_eq!(before, after, "整批拒绝必须零落库");
}

#[tokio::test]
async fn add_tasks_rejects_bad_expert_form_before_any_write() {
    let session = session();
    let err = add_tasks(
        &session,
        "beta",
        json!([task_item("1", json!({ "expert": "Rust Dev" }))]),
    )
    .await
    .expect_err("非法专家键应整批拒绝");
    assert_eq!(err.code, "ERR_BATCH_INVALID", "{err:?}");
    assert!(
        err.data["errors"]
            .as_array()
            .expect("errors")
            .iter()
            .any(|item| item["code"] == "ERR_EXPERT_INVALID"),
        "{err:?}"
    );
    assert!(
        task_stats(&session).await.contains("- total: 0"),
        "校验失败必须零落库"
    );
}

#[tokio::test]
async fn update_task_edits_pending_card_and_rejects_cycle() {
    let session = session();
    add_tasks(
        &session,
        "gamma",
        json!([
            task_item("1", json!({})),
            task_item("2", json!({ "depends_on": ["1"] }))
        ]),
    )
    .await
    .expect("建卡失败");

    let err = call_tool(
        &session,
        "update_task",
        json!({
            "slug": "gamma",
            "local_id": "1",
            "depends_on": { "add": ["2"] },
            "project_path": project_arg(&session),
        }),
    )
    .await
    .expect_err("依赖成环应拒绝");
    assert_eq!(err.code, "ERR_CYCLE_DETECTED", "{err:?}");

    let receipt = call_tool(
        &session,
        "update_task",
        json!({
            "slug": "gamma",
            "local_id": "1",
            "title": "修订后的标题",
            "expert": "reviewer-dev",
            "project_path": project_arg(&session),
        }),
    )
    .await
    .expect("update_task 应成功");
    assert!(receipt.contains("✓ 任务已更新：gamma/1"), "{receipt}");
    assert!(
        receipt.contains("下一步：改完交同一复核专家复审"),
        "{receipt}"
    );
    let query = call_tool(
        &session,
        "query_task",
        json!({ "slug": "gamma", "local_id": "1", "project_path": project_arg(&session) }),
    )
    .await
    .expect("query_task 应成功");
    assert!(query.contains("修订后的标题"), "标题应已更新：{query}");
    assert!(query.contains("reviewer-dev"), "专家键应已更新：{query}");
    assert!(
        query.contains("下一步") || query.contains("无写动作指引"),
        "{query}"
    );
}

#[tokio::test]
async fn transition_task_enforces_tool_face_and_reason() {
    let session = session();
    add_tasks(&session, "delta", json!([task_item("1", json!({}))]))
        .await
        .expect("建卡失败");

    let err = call_tool(
        &session,
        "transition_task",
        json!({
            "slug": "delta",
            "local_id": "1",
            "to_status": "completed",
            "reason": "越边",
            "project_path": project_arg(&session),
        }),
    )
    .await
    .expect_err("completed 非 dsh 词表目标，schema enum 前置校验拒收");
    assert_eq!(err.code, "ERR_TOOL_ARGS_INVALID", "{err:?}");

    let err = call_tool(
        &session,
        "transition_task",
        json!({
            "slug": "delta",
            "local_id": "1",
            "to_status": "skipped",
            "reason": " ",
            "project_path": project_arg(&session),
        }),
    )
    .await
    .expect_err("空理由应拒绝");
    assert_eq!(err.code, "ERR_REASON_REQUIRED", "{err:?}");

    let receipt = call_tool(
        &session,
        "transition_task",
        json!({
            "slug": "delta",
            "local_id": "1",
            "to_status": "skipped",
            "reason": "误建卡作废",
            "project_path": project_arg(&session),
        }),
    )
    .await
    .expect("合法流转应成功");
    assert!(receipt.contains("pending → skipped"), "{receipt}");
    assert!(receipt.contains("下一步："), "{receipt}");
}

#[tokio::test]
async fn list_query_stats_read_faces_render_cards() {
    let session = session();
    add_tasks(&session, "read-spec", json!([task_item("1", json!({}))]))
        .await
        .expect("建卡失败");
    let listing = list_tasks(&session).await;
    assert!(listing.contains("read-spec/1 [pending]"), "{listing}");
    assert!(listing.contains("待领取任务"), "{listing}");
    let query = call_tool(
        &session,
        "query_task",
        json!({ "slug": "read-spec", "local_id": "1", "project_path": project_arg(&session) }),
    )
    .await
    .expect("query_task 应成功");
    assert!(query.contains("判据 1 达成"), "判据应逐条呈现：{query}");
    assert!(query.contains("prerequisites"), "{query}");
    let stats = task_stats(&session).await;
    assert!(stats.contains("- total: 1"), "{stats}");
    assert!(stats.contains("- pending: 1"), "{stats}");
    assert!(stats.contains("unmetPending"), "{stats}");
}

#[tokio::test]
async fn submit_settle_and_review_flow_end_to_end() {
    let session = session();
    add_tasks(
        &session,
        "settle-spec",
        json!([task_item(
            "1",
            json!({ "acceptance_criteria": ["判据甲达成", "判据乙达成"] }),
        )]),
    )
    .await
    .expect("建卡失败");
    std::fs::create_dir_all(session.project_root.join("evidence")).expect("证据目录创建失败");
    std::fs::write(
        session.project_root.join("evidence").join("it.rs"),
        b"// integration evidence",
    )
    .expect("证据产物落盘失败");

    claim_fixture(&session, "settle-spec", "1");

    let err = call_tool(
        &session,
        "submit_task",
        json!({
            "slug": "settle-spec",
            "local_id": "1",
            "result": "success",
            "summary": "已完成",
            "ac_results": [{ "met": true, "evidence": "ok" }],
            "project_path": project_arg(&session),
            "session_id": SESSION_ID,
        }),
    )
    .await
    .expect_err("判据条数不符应拒");
    assert_eq!(err.code, "ERR_AC_CRITERIA_MISMATCH", "{err:?}");

    let receipt = call_tool(
        &session,
        "submit_task",
        json!({
            "slug": "settle-spec",
            "local_id": "1",
            "result": "success",
            "summary": "已完成",
            "ac_results": [
                { "met": true, "evidence": "ok" },
                { "met": true, "evidence": "ok" },
            ],
            "key_decisions": ["判据原文由工具层按定义同序回填"],
            "notes": "对齐 dsh 入参结构",
            "evidence": {
                "face": "public-api",
                "artifacts": ["evidence/it.rs"],
                "tiers": { "integration": ["evidence/it.rs"] },
            },
            "files": { "created": [".forge/docs/note.md"], "modified": [], "removed": [] },
            "commit_hash": "abc123base",
            "gate": { "compile": true, "fmt": true, "lint": true, "test": true },
            "project_path": project_arg(&session),
            "session_id": SESSION_ID,
        }),
    )
    .await
    .expect("结算应成功");
    assert!(receipt.contains("settle-spec/1 → completed"), "{receipt}");
    assert!(receipt.contains("下一步："), "{receipt}");

    let review = call_tool(
        &session,
        "review_task_ac",
        json!({
            "slug": "settle-spec",
            "local_id": "1",
            "caller": "main-agent",
            "results": [
                { "criterion": "判据甲达成", "met": true, "evidence": "复核通过" },
                { "criterion": "判据乙达成", "met": true, "evidence": "复核通过" },
            ],
            "project_path": project_arg(&session),
            "session_id": SESSION_ID,
        }),
    )
    .await
    .expect("复核应成功");
    assert!(review.contains("✓ 判据复核完成：settle-spec/1"), "{review}");
    assert!(review.contains("全部达成"), "{review}");
    assert!(
        review.contains("下一步：未达成时按修复卡重新派发"),
        "{review}"
    );

    let stats = task_stats(&session).await;
    assert!(stats.contains("- completed: 1"), "{stats}");
}

#[tokio::test]
async fn review_task_ac_requires_caller_identity_and_rejects_worker() {
    let session = session();
    add_tasks(&session, "caller-spec", json!([task_item("1", json!({}))]))
        .await
        .expect("建卡失败");
    let base_args = json!({
        "slug": "caller-spec",
        "local_id": "1",
        "session_id": SESSION_ID,
        "results": [
            { "criterion": "判据 1 达成", "met": true, "evidence": "复核通过" },
        ],
        "project_path": project_arg(&session),
    });

    let err = call_tool(&session, "review_task_ac", base_args.clone())
        .await
        .expect_err("缺席 caller 应拒绝");
    assert_eq!(err.code, "ERR_TOOL_ARGS_INVALID", "{err:?}");

    let mut unknown = base_args.clone();
    unknown["caller"] = json!("loop");
    let err = call_tool(&session, "review_task_ac", unknown)
        .await
        .expect_err("词表外 caller 应拒绝");
    assert_eq!(err.code, "ERR_TOOL_ARGS_INVALID", "{err:?}");

    let mut worker = base_args;
    worker["caller"] = json!("worker");
    let err = call_tool(&session, "review_task_ac", worker)
        .await
        .expect_err("worker 调用应拒绝");
    assert_eq!(err.code, "ERR_REVIEW_CALLER_FORBIDDEN", "{err:?}");

    let stats = task_stats(&session).await;
    assert!(stats.contains("- pending: 1"), "拒收必须零落库：{stats}");
}

#[tokio::test]
async fn requeue_task_revises_brief_and_returns_to_pending() {
    let session = session();
    add_tasks(&session, "requeue-spec", json!([task_item("1", json!({}))]))
        .await
        .expect("建卡失败");
    claim_fixture(&session, "requeue-spec", "1");

    let receipt = call_tool(
        &session,
        "requeue_task",
        json!({
            "slug": "requeue-spec",
            "local_id": "1",
            "brief": "跑飞后重写的简报",
            "reason": "worker 未结算",
            "project_path": project_arg(&session),
        }),
    )
    .await
    .expect("重排应成功");
    assert!(receipt.contains("in_progress → pending"), "{receipt}");
    assert!(receipt.contains("下一轮领取会读到新简报"), "{receipt}");
    let query = call_tool(
        &session,
        "query_task",
        json!({ "slug": "requeue-spec", "local_id": "1", "project_path": project_arg(&session) }),
    )
    .await
    .expect("query_task 应成功");
    assert!(query.contains("pending"), "{query}");
    assert!(query.contains("跑飞后重写的简报"), "简报应已替换：{query}");
}

#[tokio::test]
async fn checkpoints_record_query_and_metrics() {
    let session = session_with_runner(Arc::new(GitHashRunner));
    add_tasks(&session, "cp-spec", json!([task_item("1", json!({}))]))
        .await
        .expect("建卡失败");

    let receipt = call_tool(
        &session,
        "record_impl_checkpoint",
        json!({
            "slug": "cp-spec",
            "mark": "first-pass-complete",
            "project_path": project_arg(&session),
        }),
    )
    .await
    .expect("登记检查点应成功");
    assert!(receipt.contains("first-pass-complete"), "{receipt}");
    assert!(receipt.contains("baseCommitHash: abc123base"), "{receipt}");
    assert!(receipt.contains("tasks=1"), "{receipt}");

    let err = call_tool(
        &session,
        "record_impl_checkpoint",
        json!({
            "slug": "cp-spec",
            "mark": "first-pass-complete",
            "project_path": project_arg(&session),
        }),
    )
    .await
    .expect_err("同里程碑键重复应拒绝");
    assert_eq!(err.code, "ERR_CHECKPOINT_ALREADY_EXISTS", "{err:?}");

    let wave = call_tool(
        &session,
        "record_impl_checkpoint",
        json!({
            "slug": "cp-spec",
            "mark": "review-wave-2",
            "project_path": project_arg(&session),
        }),
    )
    .await
    .expect("显式波次应登记成功");
    assert!(wave.contains("波次 2"), "{wave}");

    let query = call_tool(
        &session,
        "query_impl_checkpoints",
        json!({ "slug": "cp-spec", "project_path": project_arg(&session) }),
    )
    .await
    .expect("查询检查点应成功");
    assert!(query.contains("first-pass-complete"), "{query}");
    assert!(query.contains("review-wave-N（波次 2）"), "{query}");
    assert!(query.contains("- metrics:"), "{query}");

    let cross = call_tool(
        &session,
        "query_impl_checkpoints",
        json!({ "marks": ["first-pass-complete"], "project_path": project_arg(&session) }),
    )
    .await
    .expect("跨容器查询应成功");
    assert!(cross.contains("cp-spec first-pass-complete"), "{cross}");
    assert!(!cross.contains("review-wave"), "marks 过滤应生效：{cross}");

    let err = call_tool(
        &session,
        "record_impl_checkpoint",
        json!({
            "slug": "cp-spec",
            "mark": "unknown-mark",
            "project_path": project_arg(&session),
        }),
    )
    .await
    .expect_err("词表外标记应拒绝");
    assert_eq!(err.code, "ERR_TOOL_ARGS_INVALID", "{err:?}");
}

fn s() -> Value {
    json!({ "type": "string" })
}

fn a(items: &Value) -> Value {
    json!({ "type": "array", "items": items })
}

fn b() -> Value {
    json!({ "type": "boolean" })
}

fn n() -> Value {
    json!({ "type": "number" })
}

fn e(values: &[&str]) -> Value {
    json!({ "type": "string", "enum": values })
}

const TIER_VOCABULARY: [&str; 6] = [
    "ui",
    "public-api",
    "internal-api",
    "function",
    "chore",
    "docs",
];

const STATUS_VOCABULARY: [&str; 8] = [
    "pending",
    "in_progress",
    "completed",
    "blocked",
    "suspended",
    "interrupted",
    "skipped",
    "rejected",
];

const TRANSITION_TARGET_VOCABULARY: [&str; 6] = [
    "pending",
    "suspended",
    "blocked",
    "skipped",
    "rejected",
    "interrupted",
];

const CHECKPOINT_MARK_VOCABULARY: [&str; 6] = [
    "first-pass-complete",
    "retro-done",
    "review-wave-N",
    "stabilized",
    "merged",
    "derived-to-child",
];

fn o(required: &[&str], fields: &Value) -> Value {
    json!({ "type": "object", "required": required, "fields": fields })
}

fn scope_fields() -> Value {
    json!({
        "created": a(&s()),
        "modified": a(&s()),
        "removed": a(&s()),
    })
}

fn deref_node<'v>(schema: &'v Value, defs: Option<&'v Value>) -> &'v Value {
    if let Some(reference) = schema.get("$ref").and_then(Value::as_str) {
        let id = reference.trim_start_matches("#/$defs/");
        return deref_node(&defs.expect("$defs 应在场")[id], defs);
    }
    if let Some(members) = schema.get("anyOf").and_then(Value::as_array)
        && let Some(member) = members
            .iter()
            .find(|m| m.get("type").and_then(Value::as_str) != Some("null"))
    {
        return deref_node(member, defs);
    }
    schema
}

fn extract_node(schema: &Value, defs: Option<&Value>) -> Value {
    let resolved = deref_node(schema, defs);
    if let Some(properties) = resolved.get("properties").and_then(Value::as_object) {
        let fields: serde_json::Map<String, Value> = properties
            .iter()
            .map(|(key, node)| (key.clone(), extract_node(node, defs)))
            .collect();
        let required = resolved
            .get("required")
            .cloned()
            .unwrap_or_else(|| json!([]));
        return json!({ "type": "object", "required": required, "fields": fields });
    }
    let type_names: Vec<&str> = match resolved.get("type") {
        Some(Value::String(t)) => vec![t.as_str()],
        Some(Value::Array(items)) => items.iter().filter_map(Value::as_str).collect(),
        _ => vec![],
    };
    let type_name = type_names
        .into_iter()
        .find(|t| *t != "null")
        .expect("schema 节点应带类型");
    if type_name == "array" {
        return json!({
            "type": "array",
            "items": extract_node(resolved.get("items").unwrap_or(&Value::Null), defs),
        });
    }
    if let Some(vocabulary) = resolved.get("enum") {
        return json!({ "type": type_name, "enum": vocabulary });
    }
    json!({ "type": type_name })
}

#[expect(
    clippy::too_many_lines,
    reason = "十一个工具的期望结构逐字段抄录自 dsh 钉住提交，折叠会牺牲逐字段可比对性"
)]
fn dsh_input_contract() -> serde_json::Map<String, Value> {
    let contract = json!({
        "add_tasks": o(
            &["slug", "tasks"],
            &json!({
                "slug": s(),
                "tasks": a(&o(
                    &[],
                    &json!({
                        "local_id": s(),
                        "title": s(),
                        "expert": s(),
                        "tiers": a(&e(&TIER_VOCABULARY)),
                        "brief": s(),
                        "acceptance_criteria": a(&s()),
                        "priority": e(&["P0", "P1", "P2"]),
                        "complexity": e(&["low", "medium", "high"]),
                        "scope": o(&[], &scope_fields()),
                        "context": a(&s()),
                        "depends_on": a(&s()),
                        "fix_of": o(
                            &[],
                            &json!({ "slug": s(), "local_id": s(), "block_source": b() }),
                        ),
                    }),
                )),
            }),
        ),
        "update_task": o(
            &["slug", "local_id"],
            &json!({
                "slug": s(),
                "local_id": s(),
                "title": s(),
                "expert": s(),
                "priority": e(&["P0", "P1", "P2"]),
                "complexity": e(&["low", "medium", "high"]),
                "brief": s(),
                "acceptance_criteria": a(&s()),
                "scope": o(&[], &scope_fields()),
                "tiers": a(&e(&TIER_VOCABULARY)),
                "context": a(&s()),
                "depends_on": o(&[], &json!({ "add": a(&s()), "remove": a(&s()) })),
            }),
        ),
        "list_tasks": o(
            &[],
            &json!({ "slug": s(), "search": s(), "status": a(&e(&STATUS_VOCABULARY)) }),
        ),
        "query_task": o(&["slug", "local_id"], &json!({ "slug": s(), "local_id": s() })),
        "task_stats": o(&[], &json!({ "slug": s() })),
        "submit_task": o(
            // result 改可选是 loop-efficiency-1 §2.4 的 preflight 场景骨架裁决（仅 preflight 可省）；
            // dsh 钉住契约中 result 必填，此处对齐本仓裁决。
            &["slug", "local_id"],
            &json!({
                "slug": s(),
                "local_id": s(),
                "result": e(&["success", "blocked"]),
                "preflight": b(),
                "summary": s(),
                "gate": o(
                    &[],
                    &json!({ "compile": b(), "fmt": b(), "lint": b(), "test": b(), "coverage": n() }),
                ),
                "ac_results": a(&o(&["met"], &json!({ "met": b(), "evidence": s() }))),
                "files": o(&[], &json!({
                    "created": a(&s()),
                    "modified": a(&s()),
                    "removed": a(&s()),
                })),
                "evidence": o(
                    &[],
                    &json!({
                        "face": e(&["ui", "public-api"]),
                        "artifacts": a(&s()),
                        "tiers": o(&[], &json!({ "integration": a(&s()), "unit": a(&s()) })),
                        "note": s(),
                    }),
                ),
                "evidence_debt": o(
                    &[],
                    &json!({ "suite": s(), "specs": a(&s()), "note": s() }),
                ),
                "blocked": o(
                    &[],
                    &json!({
                        "reason": s(),
                        "kind": e(&["new-problem", "same-family-recurrence"]),
                        "recurrence_of": s(),
                    }),
                ),
                "key_decisions": a(&s()),
                "commit_hash": s(),
                "notes": s(),
            }),
        ),
        "review_task_ac": o(
            &["slug", "local_id", "results"],
            &json!({
                "slug": s(),
                "local_id": s(),
                "results": a(&o(
                    &[],
                    &json!({
                        "criterion": s(),
                        "met": b(),
                        "evidence": s(),
                        "sources": a(&s()),
                    }),
                )),
                "note": s(),
            }),
        ),
        "transition_task": o(
            &["slug", "local_id", "to_status", "reason"],
            &json!({
                "slug": s(),
                "local_id": s(),
                "to_status": e(&TRANSITION_TARGET_VOCABULARY),
                "reason": s(),
            }),
        ),
        "requeue_task": o(
            &["slug", "local_id", "brief", "reason"],
            &json!({ "slug": s(), "local_id": s(), "brief": s(), "reason": s() }),
        ),
        "record_impl_checkpoint": o(&["slug", "mark"], &json!({ "slug": s(), "mark": s() })),
        "query_impl_checkpoints": o(
            &[],
            &json!({ "slug": s(), "marks": a(&e(&CHECKPOINT_MARK_VOCABULARY)) }),
        ),
    });
    contract.as_object().expect("契约常量应为对象").clone()
}

#[tokio::test]
async fn task_tool_input_schemas_match_the_dsh_pinned_contract() {
    let session = session();
    let tools = session
        .client
        .list_tools(None)
        .await
        .expect("tools/list 失败");
    let expected = dsh_input_contract();
    for tool in &tools.tools {
        let name = tool.name.as_ref();
        let Some(expected_node) = expected.get(name) else {
            continue;
        };
        let schema = serde_json::to_value(&tool.input_schema).expect("schema 序列化失败");
        let mut actual = extract_node(&schema, schema.get("$defs"));
        if name == "review_task_ac" {
            let required = actual["required"]
                .as_array_mut()
                .expect("required 应为数组");
            required.retain(|key| key != "caller");
        }
        let fields = actual["fields"].as_object_mut().expect("顶层应为对象节点");
        // session_id / cwd 是本 spec 新增的 hook 并入会话参数，不属于 dsh 钉住的入参结构。
        fields.remove("session_id");
        fields.remove("cwd");
        fields.remove("project_path");
        if name == "task_stats" {
            // include_loop_status 是本 spec 2.11 新增的可选参数，缺省 false 时与内核版一致。
            fields.remove("include_loop_status");
        }
        if name == "query_task" {
            // include_brief 是本 spec 3.1 新增的可选参数，缺省 false 时与内核版一致。
            fields.remove("include_brief");
        }
        if name == "review_task_ac" {
            fields.remove("caller");
        }
        if name == "submit_task" {
            // gate 四布尔必填是 loop-efficiency-1 §4 的参数必填化裁决；dsh 钉住契约中 gate 无必填。
            let gate_required = fields["gate"]["required"]
                .as_array_mut()
                .expect("gate.required 应为数组");
            gate_required.retain(|key| {
                !["compile", "fmt", "lint", "test"].contains(&key.as_str().unwrap_or_default())
            });
            // blocked.kind 扩为四值是 forge-first-pass-hardening/2.4 的 expand-scope 契约；dsh 钉住契约为两值。
            let kinds = fields["blocked"]["fields"]["kind"]["enum"]
                .as_array_mut()
                .expect("blocked.kind.enum 应为数组");
            kinds.retain(|kind| {
                !["scope-mismatch", "env-blocked"].contains(&kind.as_str().unwrap_or_default())
            });
        }
        assert_eq!(
            &actual, expected_node,
            "工具 {name} 的入参结构与 dsh 钉住提交 91a4736d 不一致"
        );
    }
}

#[tokio::test]
async fn submit_task_blocked_requires_reason_and_kind_in_vocabulary() {
    let session = session();
    add_tasks(&session, "blocked-spec", json!([task_item("1", json!({}))]))
        .await
        .expect("建卡失败");
    claim_fixture(&session, "blocked-spec", "1");

    let err = call_tool(
        &session,
        "submit_task",
        json!({
            "slug": "blocked-spec",
            "local_id": "1",
            "result": "blocked",
            "blocked": { "reason": "上游规格缺失" },
            "project_path": project_arg(&session),
            "session_id": SESSION_ID,
        }),
    )
    .await
    .expect_err("blocked 缺 kind 应按 dsh 拒收");
    assert_eq!(err.code, "ERR_TOOL_ARGS_INVALID", "{err:?}");

    let err = call_tool(
        &session,
        "submit_task",
        json!({
            "slug": "blocked-spec",
            "local_id": "1",
            "result": "blocked",
            "blocked": { "reason": "上游规格缺失", "kind": "flaky" },
            "project_path": project_arg(&session),
            "session_id": SESSION_ID,
        }),
    )
    .await
    .expect_err("blocked.kind 词表外应拒收");
    assert_eq!(err.code, "ERR_TOOL_ARGS_INVALID", "{err:?}");

    let err = call_tool(
        &session,
        "submit_task",
        json!({
            "slug": "blocked-spec",
            "local_id": "1",
            "result": "blocked",
            "blocked": { "kind": "new-problem" },
            "project_path": project_arg(&session),
            "session_id": SESSION_ID,
        }),
    )
    .await
    .expect_err("blocked.reason 必填非空");
    assert_eq!(err.code, "ERR_TOOL_ARGS_INVALID", "{err:?}");

    let err = call_tool(
        &session,
        "submit_task",
        json!({
            "slug": "blocked-spec",
            "local_id": "1",
            "result": "success",
            "blocked": { "reason": "上游规格缺失", "kind": "new-problem" },
            "project_path": project_arg(&session),
            "session_id": SESSION_ID,
        }),
    )
    .await
    .expect_err("result=success 携带 blocked 应拒收");
    assert_eq!(err.code, "ERR_TOOL_ARGS_INVALID", "{err:?}");

    let stats = task_stats(&session).await;
    assert!(
        stats.contains("- in_progress: 1"),
        "拒收必须零落库：{stats}"
    );
}

#[tokio::test]
async fn task_status_filter_rejects_unknown_vocabulary() {
    let session = session();
    let err = call_tool(
        &session,
        "list_tasks",
        json!({ "status": ["flying"], "project_path": project_arg(&session) }),
    )
    .await
    .expect_err("词表外状态应拒绝");
    assert_eq!(err.code, "ERR_TOOL_ARGS_INVALID", "{err:?}");
}

#[tokio::test]
async fn task_statuses_cover_the_eight_state_vocabulary() {
    let statuses: Vec<&str> = TaskStatus::all().iter().map(|s| s.as_str()).collect();
    assert_eq!(
        statuses,
        vec![
            "pending",
            "in_progress",
            "completed",
            "blocked",
            "suspended",
            "interrupted",
            "skipped",
            "rejected"
        ],
        "八态词表固化"
    );
}

fn dispatch_fixture(session: &TaskSession, slug: &str) {
    use forge_dispatch::events::EventType as Et;
    let mut conn = forge_task::migrations::open_task_db(
        &session.forge_home.join("db").join("forge").join("forge.db"),
        &test_now().format("%Y-%m-%d").to_string(),
    )
    .expect("任务库打开失败");
    let outcome = forge_task::claim::claim(
        &mut conn,
        &TestClock,
        &ClaimInput {
            project_key: &project_key_of(&session.project_root),
            slug,
            local_id: Some("1"),
            session_id: "dispatch-session",
            predicate: None,
        },
    )
    .expect("领取夹具失败");
    let log = forge_dispatch::events::EventLog::new(&conn, &TestClock);
    let append = |event_type: forge_dispatch::events::EventType,
                  slug: Option<&str>,
                  entity: Option<&str>,
                  session_id: Option<&str>,
                  payload: Value| {
        log.append(&forge_dispatch::events::DispatchAppend {
            project_key: project_key_of(&session.project_root),
            slug: slug.map(str::to_owned),
            event_type,
            entity_id: entity.map(str::to_owned),
            session_id: session_id.map(str::to_owned),
            payload,
        })
        .expect("调度事件追加失败");
    };
    append(
        Et::RunOpened,
        Some(slug),
        Some("run-1"),
        Some("claude-code:driver"),
        json!({}),
    );
    append(
        Et::AttemptClaimed,
        Some(slug),
        Some("att-1"),
        Some("claude-code:driver"),
        json!({
            "run_id": "run-1",
            "task_id": outcome.task_id,
            "local_id": "1",
            "attempt_seq": 1,
            "expert": "rust-dev",
        }),
    );
    append(
        Et::AttemptWorkerStarted,
        Some(slug),
        Some("att-1"),
        Some("claude-code:driver"),
        json!({ "worker_agent_id": "agent-1" }),
    );
    append(
        Et::ScheduleCreated,
        None,
        Some("chain-1"),
        None,
        json!({ "slugs": [slug, "beta"] }),
    );
    append(
        Et::ScheduleNodeDone,
        None,
        Some("chain-1"),
        None,
        json!({ "slug": slug }),
    );
}

#[tokio::test]
async fn task_stats_without_include_loop_status_matches_the_kernel_face() {
    let session = session();
    add_tasks(&session, "alpha", json!([task_item("1", json!({}))]))
        .await
        .expect("建卡失败");
    dispatch_fixture(&session, "alpha");

    let project_wide = task_stats(&session).await;
    assert!(project_wide.contains("- total: 1"), "{project_wide}");
    for banned in [
        "运行状态",
        "活跃驱动会话",
        "当前执行尝试",
        "待裁决",
        "编排链",
        "runStatus",
    ] {
        assert!(
            !project_wide.contains(banned),
            "缺省不得携带调度面「{banned}」：{project_wide}"
        );
    }

    let explicit_false = call_tool(
        &session,
        "task_stats",
        json!({
            "slug": "alpha",
            "include_loop_status": false,
            "project_path": project_arg(&session),
        }),
    )
    .await
    .expect("task_stats 应成功");
    assert!(
        explicit_false.contains("- 运行状态：运行中"),
        "容器范围缺省仍保留内核版运行状态行：{explicit_false}"
    );
    for banned in ["活跃驱动会话", "当前执行尝试", "编排链"] {
        assert!(
            !explicit_false.contains(banned),
            "include_loop_status=false 不得携带调度面「{banned}」：{explicit_false}"
        );
    }
}

#[tokio::test]
async fn task_stats_include_loop_status_exposes_run_driver_attempt_and_chain() {
    let session = session();
    add_tasks(&session, "alpha", json!([task_item("1", json!({}))]))
        .await
        .expect("建卡失败");
    dispatch_fixture(&session, "alpha");

    let receipt = call_tool(
        &session,
        "task_stats",
        json!({
            "slug": "alpha",
            "include_loop_status": true,
            "project_path": project_arg(&session),
        }),
    )
    .await
    .expect("task_stats 应成功");
    assert!(receipt.contains("- 运行状态：运行中"), "{receipt}");
    assert!(
        receipt.contains("- 活跃驱动会话：claude-code:driver"),
        "{receipt}"
    );
    assert!(
        receipt.contains("- 当前执行尝试：alpha/1（rust-dev，第 1 次尝试"),
        "{receipt}"
    );
    assert!(receipt.contains("已提醒结算：否"), "{receipt}");
    assert!(receipt.contains("- 待裁决：0 项"), "{receipt}");
    assert!(
        receipt.contains("- 编排链：alpha [已完成] → beta [当前链头]"),
        "{receipt}"
    );

    let project_wide = call_tool(
        &session,
        "task_stats",
        json!({ "include_loop_status": true, "project_path": project_arg(&session) }),
    )
    .await
    .expect("task_stats 应成功");
    assert!(
        project_wide.contains("- 编排链：alpha [已完成] → beta [当前链头]"),
        "项目范围只出编排链：{project_wide}"
    );
    assert!(
        !project_wide.contains("活跃驱动会话"),
        "项目范围无容器调度面：{project_wide}"
    );
}

#[tokio::test]
async fn query_task_renders_full_brief_scope_and_context() {
    let session = session();
    add_tasks(
        &session,
        "brief-spec",
        json!([task_item(
            "1",
            json!({
                "brief": "# 任务简报\n\n## 元数据\n- TASK_DIR: Z:\\tmp\\brief-spec\n",
                "scope": { "created": ["a.rs"], "modified": ["b.rs"], "removed": [] },
                "context": ["DOMAIN=forge-studio", "FLAGS=P1"],
            }),
        )]),
    )
    .await
    .expect("建卡失败");
    let query = call_tool(
        &session,
        "query_task",
        json!({ "slug": "brief-spec", "local_id": "1", "project_path": project_arg(&session) }),
    )
    .await
    .expect("query_task 应成功");
    assert!(
        query.contains("- brief: # 任务简报"),
        "缺省只出简报首行：{query}"
    );
    for banned in ["brief: |", "TASK_DIR", "- scope:", "DOMAIN=forge-studio"] {
        assert!(
            !query.contains(banned),
            "缺省不得携带完整简报/范围/上下文「{banned}」：{query}"
        );
    }

    let full = call_tool(
        &session,
        "query_task",
        json!({
            "slug": "brief-spec",
            "local_id": "1",
            "include_brief": true,
            "project_path": project_arg(&session),
        }),
    )
    .await
    .expect("query_task 应成功");
    assert!(full.contains("- brief: |"), "brief 应整段呈现：{full}");
    assert!(full.contains("    # 任务简报"), "{full}");
    assert!(
        full.contains("    - TASK_DIR: Z:\\tmp\\brief-spec"),
        "{full}"
    );
    assert!(full.contains("- scope:"), "{full}");
    assert!(
        full.contains("\"DOMAIN\":\"forge-studio\""),
        "context 应完整呈现：{full}"
    );
}

fn settlement_count(session: &TaskSession) -> i64 {
    let conn = forge_task::migrations::open_task_db(
        &session.forge_home.join("db").join("forge").join("forge.db"),
        &test_now().format("%Y-%m-%d").to_string(),
    )
    .expect("任务库打开失败");
    conn.query_row("SELECT COUNT(*) FROM task_settlements", [], |row| {
        row.get(0)
    })
    .expect("结算行计数失败")
}

#[tokio::test]
async fn submit_preflight_returns_skeleton_writes_nothing_and_skeleton_settles() {
    let session = session();
    add_tasks(
        &session,
        "preflight-spec",
        json!([task_item("1", json!({ "tiers": ["ui"] }))]),
    )
    .await
    .expect("建卡失败");
    claim_fixture(&session, "preflight-spec", "1");
    let before = settlement_count(&session);

    let receipt = call_tool(
        &session,
        "submit_task",
        json!({
            "slug": "preflight-spec",
            "local_id": "1",
            "result": "success",
            "preflight": true,
            "project_path": project_arg(&session),
            "session_id": SESSION_ID,
        }),
    )
    .await
    .expect("preflight 应成功");
    assert!(
        receipt.contains("preflight：preflight-spec/1（未落账）"),
        "{receipt}"
    );
    assert!(receipt.contains("\"acCount\":1"), "{receipt}");
    assert!(receipt.contains("\"tiers\":[\"ui\"]"), "{receipt}");
    assert!(
        receipt.contains("\"unmet\":[\"ac_results\",\"evidence.face\",\"evidence.artifacts\"]"),
        "{receipt}"
    );
    // 键序随 serde_json preserve_order 漂移属合法，解析为 Value 按值比较。
    assert_eq!(
        json_object_after(&receipt, "evidence:"),
        json!({ "face": "ui", "artifacts": ["<截图/报告路径>"] }),
        "{receipt}"
    );
    assert_eq!(settlement_count(&session), before, "preflight 不得写任何表");

    std::fs::create_dir_all(session.project_root.join("evidence")).expect("证据目录创建失败");
    std::fs::write(
        session.project_root.join("evidence").join("shot.png"),
        b"png",
    )
    .expect("证据产物落盘失败");
    let settle = call_tool(
        &session,
        "submit_task",
        json!({
            "slug": "preflight-spec",
            "local_id": "1",
            "result": "success",
            "summary": "已完成",
            "ac_results": [{ "met": true, "evidence": "ok" }],
            "gate": { "compile": true, "fmt": true, "lint": true, "test": true },
            "evidence": { "face": "ui", "artifacts": ["evidence/shot.png"] },
            "project_path": project_arg(&session),
            "session_id": SESSION_ID,
        }),
    )
    .await
    .expect("骨架照填判断性字段后应通过校验");
    assert!(settle.contains("preflight-spec/1 → completed"), "{settle}");
    assert_eq!(settlement_count(&session), before + 1, "落账恰一行");
}

#[tokio::test]
async fn preflight_with_result_success_returns_only_success_form() {
    let session = session();
    add_tasks(
        &session,
        "preflight-success-spec",
        json!([task_item("1", json!({ "tiers": ["function"] }))]),
    )
    .await
    .expect("建卡失败");
    claim_fixture(&session, "preflight-success-spec", "1");
    let receipt = call_tool(
        &session,
        "submit_task",
        json!({
            "slug": "preflight-success-spec",
            "local_id": "1",
            "result": "success",
            "preflight": true,
            "project_path": project_arg(&session),
            "session_id": SESSION_ID,
        }),
    )
    .await
    .expect("preflight 应成功");
    assert!(receipt.contains("success 形态骨架"), "{receipt}");
    assert!(receipt.contains("summary:\"<一句话结果>\""), "{receipt}");
    assert!(
        receipt.contains("gate:{ compile:true, fmt:true, lint:true, test:true }"),
        "{receipt}"
    );
    assert!(
        receipt.contains(r#""tiers":{"unit":["<单测路径>"]}"#),
        "{receipt}"
    );
    assert!(
        !receipt.contains("blocked 形态骨架"),
        "result=success 时不得回 blocked 形态：{receipt}"
    );
    assert!(
        !receipt.contains("result:\"blocked\""),
        "result=success 时不得回 blocked 骨架：{receipt}"
    );
}

#[tokio::test]
async fn preflight_with_result_blocked_returns_only_blocked_form() {
    let session = session();
    add_tasks(
        &session,
        "preflight-blocked-spec",
        json!([task_item("1", json!({}))]),
    )
    .await
    .expect("建卡失败");
    claim_fixture(&session, "preflight-blocked-spec", "1");
    let receipt = call_tool(
        &session,
        "submit_task",
        json!({
            "slug": "preflight-blocked-spec",
            "local_id": "1",
            "result": "blocked",
            "preflight": true,
            "project_path": project_arg(&session),
            "session_id": SESSION_ID,
        }),
    )
    .await
    .expect("preflight 应成功");
    assert!(receipt.contains("blocked 形态骨架"), "{receipt}");
    assert!(
        receipt.contains(
            "blocked:{ reason:\"<受阻事项>\", kind:\"new-problem|same-family-recurrence|scope-mismatch|env-blocked\" }"
        ),
        "{receipt}"
    );
    assert!(receipt.contains("commit_hash:"), "{receipt}");
    assert!(
        receipt.contains("\"unmet\":[\"blocked.reason\",\"blocked.kind\"]"),
        "{receipt}"
    );
    assert!(
        !receipt.contains("success 形态骨架"),
        "result=blocked 时不得回 success 形态：{receipt}"
    );
    assert!(
        !receipt.contains("summary:\"<一句话结果>\""),
        "result=blocked 时不得回 success 骨架：{receipt}"
    );
}

#[tokio::test]
async fn preflight_without_result_returns_both_forms_and_writes_nothing() {
    let session = session();
    add_tasks(
        &session,
        "preflight-both-spec",
        json!([task_item("1", json!({ "tiers": ["ui"] }))]),
    )
    .await
    .expect("建卡失败");
    claim_fixture(&session, "preflight-both-spec", "1");
    let before = settlement_count(&session);
    let receipt = call_tool(
        &session,
        "submit_task",
        json!({
            "slug": "preflight-both-spec",
            "local_id": "1",
            "preflight": true,
            "project_path": project_arg(&session),
            "session_id": SESSION_ID,
        }),
    )
    .await
    .expect("preflight 应成功");
    assert!(receipt.contains("success 形态骨架"), "{receipt}");
    assert!(receipt.contains("blocked 形态骨架"), "{receipt}");
    assert!(receipt.contains("summary:\"<一句话结果>\""), "{receipt}");
    assert!(receipt.contains("result:\"blocked\""), "{receipt}");
    assert_eq!(settlement_count(&session), before, "preflight 不得写任何表");
}

#[tokio::test]
async fn submit_ac_count_mismatch_copy_carries_fix_hint() {
    let session = session();
    add_tasks(
        &session,
        "ac-mismatch-spec",
        json!([task_item("1", json!({}))]),
    )
    .await
    .expect("建卡失败");
    claim_fixture(&session, "ac-mismatch-spec", "1");
    let err = call_tool(
        &session,
        "submit_task",
        json!({
            "slug": "ac-mismatch-spec",
            "local_id": "1",
            "result": "success",
            "summary": "已完成",
            "ac_results": [
                { "met": true, "evidence": "ok" },
                { "met": true, "evidence": "ok" },
            ],
            "project_path": project_arg(&session),
            "session_id": SESSION_ID,
        }),
    )
    .await
    .expect_err("条数不符应拒");
    assert_eq!(err.code, "ERR_AC_CRITERIA_MISMATCH", "{err}");
    assert!(
        err.message.contains("应为 ac_results:[{met,evidence}] × 1"),
        "{err}"
    );
    assert!(
        err.message.contains("一条判据拆成多条 met 时合并为一条"),
        "{err}"
    );
}

#[tokio::test]
async fn submit_blocked_settlement_without_ac_results_is_accepted() {
    let session = session();
    add_tasks(
        &session,
        "blocked-no-ac-spec",
        json!([task_item(
            "1",
            json!({ "acceptance_criteria": ["判据甲达成", "判据乙达成"] }),
        )]),
    )
    .await
    .expect("建卡失败");
    claim_fixture(&session, "blocked-no-ac-spec", "1");
    let receipt = call_tool(
        &session,
        "submit_task",
        json!({
            "slug": "blocked-no-ac-spec",
            "local_id": "1",
            "result": "blocked",
            "blocked": { "reason": "依赖的上游卡未交付", "kind": "new-problem" },
            "project_path": project_arg(&session),
            "session_id": SESSION_ID,
        }),
    )
    .await
    .expect("blocked 结算不带 ac_results 应放行");
    assert!(receipt.contains("blocked-no-ac-spec/1 →"), "{receipt}");
}

#[tokio::test]
async fn submit_blocked_settlement_with_ac_results_still_checks_count() {
    let session = session();
    add_tasks(
        &session,
        "blocked-ac-spec",
        json!([task_item(
            "1",
            json!({ "acceptance_criteria": ["判据甲达成", "判据乙达成"] }),
        )]),
    )
    .await
    .expect("建卡失败");
    claim_fixture(&session, "blocked-ac-spec", "1");
    let err = call_tool(
        &session,
        "submit_task",
        json!({
            "slug": "blocked-ac-spec",
            "local_id": "1",
            "result": "blocked",
            "ac_results": [{ "met": false, "evidence": "受阻：门禁未过" }],
            "blocked": { "reason": "cargo gate 失败", "kind": "new-problem" },
            "project_path": project_arg(&session),
            "session_id": SESSION_ID,
        }),
    )
    .await
    .expect_err("blocked 带 ac_results 仍应校验条数");
    assert_eq!(err.code, "ERR_AC_CRITERIA_MISMATCH", "{err}");
}

#[tokio::test]
async fn submit_blocked_settlement_with_matching_ac_results_is_accepted() {
    let session = session();
    add_tasks(
        &session,
        "blocked-ac-match-spec",
        json!([task_item(
            "1",
            json!({ "acceptance_criteria": ["判据甲达成", "判据乙达成"] }),
        )]),
    )
    .await
    .expect("建卡失败");
    claim_fixture(&session, "blocked-ac-match-spec", "1");
    let receipt = call_tool(
        &session,
        "submit_task",
        json!({
            "slug": "blocked-ac-match-spec",
            "local_id": "1",
            "result": "blocked",
            "ac_results": [
                { "met": false, "evidence": "受阻：门禁未过" },
                { "met": false, "evidence": "受阻：依赖未交付" },
            ],
            "blocked": { "reason": "cargo gate 失败", "kind": "new-problem" },
            "project_path": project_arg(&session),
            "session_id": SESSION_ID,
        }),
    )
    .await
    .expect("blocked 带同数 ac_results 应放行");
    assert!(receipt.contains("blocked-ac-match-spec/1 →"), "{receipt}");
}

#[tokio::test]
async fn submit_tier_paths_outside_artifacts_copy_carries_fix_hint() {
    let session = session();
    add_tasks(
        &session,
        "tier-path-spec",
        json!([task_item("1", json!({}))]),
    )
    .await
    .expect("建卡失败");
    claim_fixture(&session, "tier-path-spec", "1");
    let err = call_tool(
        &session,
        "submit_task",
        json!({
            "slug": "tier-path-spec",
            "local_id": "1",
            "result": "success",
            "summary": "已完成",
            "ac_results": [{ "met": true, "evidence": "ok" }],
            "evidence": {
                "face": "public-api",
                "artifacts": ["evidence/shot.png"],
                "tiers": { "integration": ["evidence/it.rs"] },
            },
            "project_path": project_arg(&session),
            "session_id": SESSION_ID,
        }),
    )
    .await
    .expect_err("tiers 路径未入 artifacts 应拒");
    assert_eq!(err.code, "ERR_EVIDENCE_TIER_NOT_IN_ARTIFACTS", "{err}");
    assert!(
        err.message
            .contains("把该路径同时加入 evidence.artifacts（骨架见 preflight）"),
        "{err}"
    );
}

#[tokio::test]
async fn submit_missing_tier_evidence_copy_carries_minimal_shape() {
    let session = session();
    add_tasks(
        &session,
        "min-shape-spec",
        json!([task_item("1", json!({}))]),
    )
    .await
    .expect("建卡失败");
    claim_fixture(&session, "min-shape-spec", "1");
    let err = call_tool(
        &session,
        "submit_task",
        json!({
            "slug": "min-shape-spec",
            "local_id": "1",
            "result": "success",
            "summary": "已完成",
            "ac_results": [{ "met": true, "evidence": "ok" }],
            "project_path": project_arg(&session),
            "session_id": SESSION_ID,
        }),
    )
    .await
    .expect_err("internal-api 档缺证据应拒");
    assert_eq!(err.code, "ERR_RUNTIME_EVIDENCE_REQUIRED", "{err}");
    // 键序随 serde_json preserve_order 漂移属合法，解析为 Value 按值比较。
    assert_eq!(
        json_object_after(&err.message, "最小形态："),
        json!({ "artifacts": ["<集成测试路径>"], "tiers": { "integration": ["<集成测试路径>"] } }),
        "{err}"
    );
}

#[tokio::test]
async fn submit_ui_card_evidence_without_face_carries_fix_hint() {
    let session = session();
    add_tasks(
        &session,
        "face-missing-spec",
        json!([task_item("1", json!({ "tiers": ["ui"] }))]),
    )
    .await
    .expect("建卡失败");
    claim_fixture(&session, "face-missing-spec", "1");
    let err = call_tool(
        &session,
        "submit_task",
        json!({
            "slug": "face-missing-spec",
            "local_id": "1",
            "result": "success",
            "summary": "已完成",
            "ac_results": [{ "met": true, "evidence": "ok" }],
            "evidence": { "artifacts": ["evidence/shot.png"] },
            "project_path": project_arg(&session),
            "session_id": SESSION_ID,
        }),
    )
    .await
    .expect_err("ui 卡缺 face 应拒");
    assert!(
        err.message
            .contains("evidence.face / evidence.artifacts — expected both given together"),
        "{err}"
    );
    assert!(err.message.contains("ui → face:\"ui\""), "{err}");
}

#[tokio::test]
async fn update_task_auto_restore_resolves_blocked_escalations() {
    use forge_dispatch::escalations::{EscalationOpenInput, fold_open, open_escalation};
    use forge_dispatch::events::{EventLog, Stream};

    let session = session();
    let slug = "update-restore-esc";
    add_tasks(
        &session,
        slug,
        json!([
            task_item("1", json!({ "tiers": ["chore"] })),
            task_item("2", json!({ "tiers": ["chore"] })),
        ]),
    )
    .await
    .expect("建卡失败");
    claim_fixture(&session, slug, "1");
    call_tool(
        &session,
        "submit_task",
        json!({
            "slug": slug,
            "local_id": "1",
            "result": "success",
            "summary": "前置已完成",
            "ac_results": [{ "met": true, "evidence": "ok" }],
            "project_path": project_arg(&session),
            "session_id": SESSION_ID,
        }),
    )
    .await
    .expect("完成前置卡失败");
    call_tool(
        &session,
        "transition_task",
        json!({
            "slug": slug,
            "local_id": "2",
            "to_status": "blocked",
            "reason": "等待前置",
            "project_path": project_arg(&session),
        }),
    )
    .await
    .expect("阻塞等待卡失败");

    let db_path = session.forge_home.join("db").join("forge").join("forge.db");
    let project_key = project_key_of(&session.project_root);
    let task2_id = {
        let conn = forge_task::migrations::open_task_db(
            &db_path,
            &test_now().format("%Y-%m-%d").to_string(),
        )
        .expect("开库失败");
        let task_id = forge_task::repos::TaskRepo::new(&conn)
            .container_task_id(&project_key, slug, "2")
            .expect("查 task_id")
            .expect("task 2 存在");
        open_escalation(
            &conn,
            &TestClock,
            &EscalationOpenInput {
                project_key: &project_key,
                slug,
                kind: "escalated",
                task_id: &task_id,
                local_id: "2",
                detail: "等待卡旧裁决",
                session_id: None,
            },
        )
        .expect("登记待裁决");
        task_id
    };

    let receipt = call_tool(
        &session,
        "update_task",
        json!({
            "slug": slug,
            "local_id": "2",
            "depends_on": { "add": ["1"] },
            "project_path": project_arg(&session),
        }),
    )
    .await
    .expect("update_task 失败");
    assert!(receipt.contains("restored:"), "{receipt}");

    let conn =
        forge_task::migrations::open_task_db(&db_path, &test_now().format("%Y-%m-%d").to_string())
            .expect("开库失败");
    let events = EventLog::new(&conn, &TestClock)
        .list_by_scope(&project_key, Stream::Escalation, Some(slug))
        .expect("读待裁决流");
    let open = fold_open(&events, &|id| {
        (id == task2_id).then(|| "blocked".to_owned())
    });
    assert_eq!(open.len(), 0);
}

#[tokio::test]
async fn transition_task_skip_auto_restore_resolves_waiter_escalations() {
    use forge_dispatch::escalations::{EscalationOpenInput, fold_open, open_escalation};
    use forge_dispatch::events::{EventLog, Stream};

    let session = session();
    let slug = "transition-restore-esc";
    add_tasks(
        &session,
        slug,
        json!([
            task_item("1", json!({ "tiers": ["chore"] })),
            task_item("2", json!({ "tiers": ["chore"], "depends_on": ["1"] })),
        ]),
    )
    .await
    .expect("建卡失败");
    call_tool(
        &session,
        "transition_task",
        json!({
            "slug": slug,
            "local_id": "2",
            "to_status": "blocked",
            "reason": "等待 1",
            "project_path": project_arg(&session),
        }),
    )
    .await
    .expect("阻塞 2 失败");

    let db_path = session.forge_home.join("db").join("forge").join("forge.db");
    let project_key = project_key_of(&session.project_root);
    let task2_id = {
        let conn = forge_task::migrations::open_task_db(
            &db_path,
            &test_now().format("%Y-%m-%d").to_string(),
        )
        .expect("开库失败");
        let task_id = forge_task::repos::TaskRepo::new(&conn)
            .container_task_id(&project_key, slug, "2")
            .expect("查 task_id")
            .expect("task 2 存在");
        open_escalation(
            &conn,
            &TestClock,
            &EscalationOpenInput {
                project_key: &project_key,
                slug,
                kind: "triage_over_limit",
                task_id: &task_id,
                local_id: "2",
                detail: "等待卡受阻超限",
                session_id: None,
            },
        )
        .expect("登记待裁决");
        task_id
    };

    let receipt = call_tool(
        &session,
        "transition_task",
        json!({
            "slug": slug,
            "local_id": "1",
            "to_status": "skipped",
            "reason": "跳过前置 1",
            "project_path": project_arg(&session),
        }),
    )
    .await
    .expect("transition_task skipped 失败");
    assert!(receipt.contains("triage_over_limit"), "{receipt}");

    let conn =
        forge_task::migrations::open_task_db(&db_path, &test_now().format("%Y-%m-%d").to_string())
            .expect("开库失败");
    let status = forge_task::repos::TaskRepo::new(&conn)
        .status_of(&project_key, &task2_id)
        .expect("查状态");
    assert_eq!(status.as_deref(), Some("pending"));
    let events = EventLog::new(&conn, &TestClock)
        .list_by_scope(&project_key, Stream::Escalation, Some(slug))
        .expect("读待裁决流");
    let open = fold_open(&events, &|id| {
        (id == task2_id).then(|| "blocked".to_owned())
    });
    assert_eq!(open.len(), 0);
}

#[tokio::test]
async fn update_task_updates_tiers_and_enforces_spec_tiers_subset() {
    let session = session();
    let slug = "tiers-subset-mcp";
    call_tool(
        &session,
        "create_spec",
        json!({
            "slug": slug,
            "title": "档位子集规格",
            "tiers": ["internal-api", "public-api"],
            "goals": [{ "title": "目标一", "acs": ["判据一"] }],
            "project_path": project_arg(&session),
        }),
    )
    .await
    .expect("create_spec 失败");

    add_tasks(
        &session,
        slug,
        json!([task_item("1", json!({ "tiers": ["internal-api"] }))]),
    )
    .await
    .expect("建卡失败");

    let receipt = call_tool(
        &session,
        "update_task",
        json!({
            "slug": slug,
            "local_id": "1",
            "title": "双档卡",
            "brief": "同事务写入",
            "tiers": ["internal-api", "public-api"],
            "project_path": project_arg(&session),
        }),
    )
    .await
    .expect("合法子集 tiers 更新应成功");
    assert!(
        receipt.contains("✓ 任务已更新：tiers-subset-mcp/1"),
        "{receipt}"
    );

    let query = call_tool(
        &session,
        "query_task",
        json!({
            "slug": slug,
            "local_id": "1",
            "include_brief": true,
            "project_path": project_arg(&session),
        }),
    )
    .await
    .expect("query_task 失败");
    assert!(query.contains("双档卡"), "{query}");
    assert!(query.contains("同事务写入"), "{query}");
    assert!(query.contains("internal-api"), "{query}");
    assert!(query.contains("public-api"), "{query}");

    let err = call_tool(
        &session,
        "update_task",
        json!({
            "slug": slug,
            "local_id": "1",
            "title": "越界不应落库",
            "brief": "越界不应落库",
            "tiers": ["ui"],
            "project_path": project_arg(&session),
        }),
    )
    .await
    .expect_err("超出 spec tiers 应拒绝");
    assert_eq!(err.code, "ERR_TIERS_NOT_IN_SPEC", "{err:?}");

    let after_reject = call_tool(
        &session,
        "query_task",
        json!({
            "slug": slug,
            "local_id": "1",
            "include_brief": true,
            "project_path": project_arg(&session),
        }),
    )
    .await
    .expect("query_task 失败");
    assert!(after_reject.contains("双档卡"), "{after_reject}");
    assert!(after_reject.contains("同事务写入"), "{after_reject}");
    assert!(!after_reject.contains("越界不应落库"), "{after_reject}");
    assert!(
        after_reject.contains("- tiers: internal-api/public-api"),
        "{after_reject}"
    );
}
