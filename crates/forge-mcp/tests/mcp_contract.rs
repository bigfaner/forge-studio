#![cfg(test)]

#[cfg(test)]
mod support;

use std::path::Path;

use serde_json::{Value, json};

use support::{call_tool, project_key_of, session, ui_transition};

use forge_mcp::ForgeMcpError;

const BUG_TOOL_NAMES: [&str; 5] = [
    "record_bug",
    "resolve_bug",
    "update_bug",
    "get_bug",
    "list_bugs",
];

const EXPECTED_TOOL_NAMES: [&str; 42] = [
    "claim_task",
    "stop_task_loop",
    "submit_triage",
    "create_spec",
    "update_spec",
    "replace_spec_goals",
    "transition_spec",
    "query_spec",
    "list_specs",
    "create_roadmap",
    "update_roadmap",
    "transition_roadmap",
    "query_roadmap",
    "list_roadmaps",
    "create_milestone",
    "update_milestone",
    "move_milestone",
    "transition_milestone",
    "query_milestone",
    "list_milestones",
    "restore_context",
    "forge_dirs",
    "forge_resolve_path",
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
    "create_schedule",
    "update_schedule",
    "stop_schedule",
    "record_bug",
    "resolve_bug",
    "update_bug",
    "get_bug",
    "list_bugs",
];

fn goal(title: &str, criterion: &str) -> Value {
    json!({ "title": title, "acs": [criterion] })
}

fn create_args(slug: &str) -> Value {
    json!({
        "slug": slug,
        "title": format!("规格 {slug}"),
        "goals": [goal("目标一", "目标一完成")],
    })
}

async fn seed_spec(slug: &str) -> (support::TestSession, String) {
    let session = session();
    let key = project_key_of(&session.project_root);
    let mut args = create_args(slug);
    args["project_path"] = json!(session.project_root.to_string_lossy());
    let receipt = call_tool(&session, "create_spec", args)
        .await
        .expect("create_spec 应成功");
    assert!(
        receipt.contains("当前阶段：草稿"),
        "回执缺当前阶段：{receipt}"
    );
    (session, key)
}

#[tokio::test]
async fn tools_list_exposes_exactly_the_builtin_tools() {
    let session = session();
    let tools = session
        .client
        .list_tools(None)
        .await
        .expect("tools/list 失败");
    let mut names: Vec<&str> = tools.tools.iter().map(|t| t.name.as_ref()).collect();
    names.sort_unstable();
    let mut expected = EXPECTED_TOOL_NAMES.to_vec();
    expected.sort_unstable();
    assert_eq!(names, expected, "工具清单与冻结的内置工具集不一致");
    let mut exported = forge_mcp::tools::TOOL_NAMES.clone();
    exported.sort_unstable();
    assert_eq!(
        exported, names,
        "TOOL_NAMES 必须与 MCP 路由注册表保持完全一致"
    );
    for banned in [
        "enter_spec",
        "exit_spec",
        "dispatch",
        "run_task",
        "task_loop",
        "hook_",
        "dispatch_task",
    ] {
        assert!(
            !names
                .iter()
                .any(|n| n.contains(banned) && *n != "stop_task_loop"),
            "工具集不应含 {banned} 类工具：{names:?}"
        );
    }
}

#[tokio::test]
async fn tools_list_schemas_are_host_compatible() {
    let session = session();
    let tools = session
        .client
        .list_tools(None)
        .await
        .expect("tools/list 失败");
    let mut total_bytes = 0usize;
    for tool in &tools.tools {
        let actual = serde_json::to_value(&tool.input_schema).expect("schema 序列化失败");
        assert_host_compatible_schema(tool.name.as_ref(), &actual, "$");
        let compact = serde_json::to_string(&json!({
            "name": tool.name,
            "description": tool.description,
            "parameters": actual,
        }))
        .expect("工具定义序列化失败");
        let size = compact.len();
        assert!(
            size < 4096,
            "工具 {} 紧凑 schema 为 {}B，须小于 4096B（否则宿主 eager 加载会丢弃）",
            tool.name,
            size
        );
        total_bytes += size;
    }
    // 32KB 预算按 37 工具面冻结；bug 五工具按 spec 强制入场后按 ~880B/工具比例扩容。
    assert!(
        total_bytes <= 36_864,
        "全部工具紧凑 schema 总计 {total_bytes}B，超过 36KB token 预算"
    );
}

fn assert_host_compatible_schema(tool: &str, value: &Value, path: &str) {
    match value {
        Value::Object(map) => {
            for banned in ["$defs", "$ref", "anyOf", "oneOf", "allOf", "not"] {
                assert!(
                    !map.contains_key(banned),
                    "工具 {tool} 的 schema 在 {path} 含宿主不兼容关键字 {banned}"
                );
            }
            if let Some(ty) = map.get("type") {
                assert!(
                    ty.is_string(),
                    "工具 {tool} 的 schema 在 {path}.type 含联合类型 {ty}（须归约为单类型字符串）"
                );
            }
            for (k, child) in map {
                assert_host_compatible_schema(tool, child, &format!("{path}.{k}"));
            }
        }
        Value::Array(items) => {
            for (i, item) in items.iter().enumerate() {
                assert_host_compatible_schema(tool, item, &format!("{path}[{i}]"));
            }
        }
        _ => {}
    }
}

#[tokio::test]
async fn tools_list_schema_snapshot_matches_frozen_expectations() {
    let session = session();
    let tools = session
        .client
        .list_tools(None)
        .await
        .expect("tools/list 失败");
    for tool in &tools.tools {
        let actual = serde_json::to_value(&tool.input_schema).expect("schema 序列化失败");
        let expected = expected_schema(tool.name.as_ref());
        // bug 五工具的快照是 dsh 正本结构（剥离 description）——对照两侧剥掉
        // description 只比结构；其余工具快照含描述，仍全量对照。
        let actual = if BUG_TOOL_NAMES.contains(&tool.name.as_ref()) {
            strip_descriptions(actual)
        } else {
            actual
        };
        assert_eq!(
            actual, expected,
            "工具 {} 的 inputSchema 与冻结快照不一致",
            tool.name
        );
    }
}

/// dsh 快照正本注明来源 commit 的元数据键，对照前摘除。
fn strip_snapshot_metadata(mut value: Value) -> Value {
    if let Value::Object(map) = &mut value {
        map.remove("$dsh_source");
    }
    value
}

/// 递归剥离全部 `description` 字段——dsh 正本对照只比结构。
fn strip_descriptions(value: Value) -> Value {
    match value {
        Value::Object(map) => Value::Object(
            map.into_iter()
                .filter(|(k, _)| k != "description")
                .map(|(k, v)| (k, strip_descriptions(v)))
                .collect(),
        ),
        Value::Array(items) => Value::Array(items.into_iter().map(strip_descriptions).collect()),
        other => other,
    }
}

fn expected_schema(name: &str) -> Value {
    let path = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("tests")
        .join("snapshots")
        .join(format!("{name}.json"));
    let raw = std::fs::read_to_string(&path).expect("schema 快照读取失败");
    let value: Value = serde_json::from_str(&raw).expect("schema 快照解析失败");
    strip_snapshot_metadata(value)
}

#[tokio::test]
async fn bug_tools_match_dsh_contract_and_keep_descriptions_concise() {
    let session = session();
    let tools = session
        .client
        .list_tools(None)
        .await
        .expect("tools/list 失败");
    assert!(
        !tools.tools.iter().any(|t| t.name.as_ref() == "bug_stats"),
        "bug_stats 不进工具面（dsh 口径剪裁）"
    );
    for tool in &tools.tools {
        let name = tool.name.as_ref();
        if !BUG_TOOL_NAMES.contains(&name) {
            continue;
        }
        let schema = serde_json::to_value(&tool.input_schema).expect("schema 序列化失败");
        if name == "list_bugs" {
            for banned in ["error_types", "recurrence_only"] {
                assert!(
                    schema["properties"].get(banned).is_none(),
                    "list_bugs 不含内核超集参数 {banned}"
                );
            }
        }
        let description = tool.description.as_deref().unwrap_or_default();
        assert!(
            description.chars().count() <= 200,
            "工具 {name} 的 description 超过 200 字符"
        );
        assert_schema_descriptions_cap(&schema, name, 120);
        assert_host_compatible_schema(name, &schema, "$");
    }
}

/// bug 工具的参数/嵌套 description 上限（120 字符，规格逐 AC 断言）。
fn assert_schema_descriptions_cap(value: &Value, tool: &str, cap: usize) {
    if let Some(description) = value.get("description").and_then(Value::as_str) {
        assert!(
            description.chars().count() <= cap,
            "工具 {tool} 的 description 超过 {cap} 字符：{description}"
        );
    }
    match value {
        Value::Object(map) => {
            for (_, child) in map {
                assert_schema_descriptions_cap(child, tool, cap);
            }
        }
        Value::Array(items) => {
            for item in items {
                assert_schema_descriptions_cap(item, tool, cap);
            }
        }
        _ => {}
    }
}

#[tokio::test]
async fn submit_task_schema_requires_gate_booleans_and_keeps_descriptions_concise() {
    let session = session();
    let tools = session
        .client
        .list_tools(None)
        .await
        .expect("tools/list 失败");
    let tool = tools
        .tools
        .iter()
        .find(|t| t.name.as_ref() == "submit_task")
        .expect("submit_task 工具应存在");
    let schema = serde_json::to_value(&tool.input_schema).expect("schema 序列化失败");
    assert_schema_descriptions_concise(&schema, "$");
    let gate = &schema["properties"]["gate"];
    let gate_required = gate["required"].as_array().expect("gate.required 应为数组");
    for key in ["compile", "fmt", "lint", "test"] {
        assert!(
            gate_required.iter().any(|v| v == key),
            "gate.required 应含 {key}"
        );
    }
    assert!(
        !gate_required.iter().any(|v| v == "coverage"),
        "coverage 应保持可选"
    );
    assert_eq!(gate["properties"]["coverage"]["type"], "number");
}

fn assert_schema_descriptions_concise(value: &Value, path: &str) {
    if let Some(description) = value.get("description").and_then(Value::as_str) {
        assert!(
            description.chars().count() <= 200,
            "{path} 的 description 超过 200 字符"
        );
    }
    match value {
        Value::Object(map) => {
            for (k, child) in map {
                assert_schema_descriptions_concise(child, &format!("{path}.{k}"));
            }
        }
        Value::Array(items) => {
            for (i, item) in items.iter().enumerate() {
                assert_schema_descriptions_concise(item, &format!("{path}[{i}]"));
            }
        }
        _ => {}
    }
}

#[tokio::test]
async fn create_spec_writes_receipt_and_persists_row_and_doc() {
    let session = session();
    let mut args = create_args("alpha");
    args["project_path"] = json!(session.project_root.to_string_lossy());
    let receipt = call_tool(&session, "create_spec", args)
        .await
        .expect("create_spec 应成功");
    assert!(receipt.contains("当前阶段：草稿"), "缺当前阶段：{receipt}");
    assert!(receipt.contains("下一步可做："), "缺下一步指引：{receipt}");
    let receipt = call_tool(
        &session,
        "list_specs",
        json!({ "project_path": session.project_root.to_string_lossy() }),
    )
    .await
    .expect("list_specs 应成功");
    assert!(
        receipt.contains("- alpha [draft]"),
        "spec 行应可列出：{receipt}"
    );
    let doc = session.project_root.join(".forge/specs/alpha/spec.md");
    assert!(doc.is_file(), "spec.md 应落盘");
}

#[tokio::test]
async fn create_spec_duplicate_slug_returns_structured_error() {
    let (session, _key) = seed_spec("dupe").await;
    let mut args = create_args("dupe");
    args["project_path"] = json!(session.project_root.to_string_lossy());
    let err = call_tool(&session, "create_spec", args)
        .await
        .expect_err("重复 slug 应拒绝");
    assert_eq!(err.code, "ERR_SPEC_DUPLICATE_SLUG", "{err:?}");
}

#[tokio::test]
async fn tool_args_invalid_maps_to_args_invalid_code() {
    let session = session();
    let err = call_tool(&session, "create_spec", json!({ "title": "缺 slug" }))
        .await
        .expect_err("缺必填应拒绝");
    assert_eq!(err.code, "ERR_TOOL_ARGS_INVALID", "{err:?}");
}

#[tokio::test]
async fn create_spec_rejects_escape_doc_paths_with_structured_error() {
    let session = session();
    for bad in ["..\\escape.md", "../escape.md", "C:/x/y.md"] {
        let mut args = create_args("escape");
        args["doc_path"] = json!(bad);
        args["project_path"] = json!(session.project_root.to_string_lossy());
        let err = call_tool(&session, "create_spec", args)
            .await
            .expect_err("越界 doc_path 应拒绝");
        assert_eq!(err.code, "ERR_SPEC_DOC_PATH_INVALID", "path={bad} {err:?}");
    }
    let receipt = call_tool(
        &session,
        "list_specs",
        json!({ "project_path": session.project_root.to_string_lossy() }),
    )
    .await
    .expect("list_specs 应成功");
    assert!(!receipt.contains("escape"), "非法路径应零落库：{receipt}");
    assert!(
        !session.project_root.join("escape.md").exists(),
        "越界文件不应落盘"
    );
}

#[tokio::test]
async fn transition_receipt_carries_terminal_stage_and_ledger_actor() {
    let (session, _key) = seed_spec("flow").await;
    let mut args = create_args("flow");
    args["to"] = json!("awaiting_approval");
    let receipt = call_tool(&session, "transition_spec", args)
        .await
        .expect("流转应成功");
    assert!(receipt.contains("从「草稿」流转到「待评审」"), "{receipt}");
    assert!(
        receipt.contains("当前阶段：待评审"),
        "缺当前阶段：{receipt}"
    );
    assert!(
        receipt.contains("阶段指令（评审派发）")
            && receipt.contains("不派评审，等用户自行审阅")
            && receipt.contains("两项都经用户确认，确认前不派评审")
            && receipt.contains("结论在对话里汇总、不落盘"),
        "送审回执须带评审派发阶段指令：{receipt}"
    );
    let receipt = call_tool(
        &session,
        "transition_spec",
        json!({
            "slug": "flow",
            "to": "approved",
            "project_path": session.project_root.to_string_lossy(),
        }),
    )
    .await
    .expect("批准应成功");
    assert!(
        receipt.contains("从「待评审」流转到「已批准」")
            && !receipt.contains("阶段指令（评审派发）"),
        "非送审边不附评审派发指令：{receipt}"
    );
    assert!(
        receipt.contains("阶段指令（设计）")
            && receipt.contains("不做设计")
            && receipt.contains("产物清单与范围由该技能经用户确认")
            && receipt.contains("是否执行由用户明确指示"),
        "批准边须带设计阶段指令：{receipt}"
    );
    let receipt = call_tool(
        &session,
        "transition_spec",
        json!({
            "slug": "flow",
            "to": "in_progress",
            "project_path": session.project_root.to_string_lossy(),
        }),
    )
    .await
    .expect("开工应成功");
    assert!(
        !receipt.contains("阶段指令（") && receipt.contains("继续、暂停或停止任务循环"),
        "无阶段问题的边不附指令，下一步对齐 dsh：{receipt}"
    );
    let receipt = call_tool(
        &session,
        "query_spec",
        json!({
            "slug": "flow",
            "include": ["transitions"],
            "project_path": session.project_root.to_string_lossy(),
        }),
    )
    .await
    .expect("query_spec 应成功");
    assert!(
        receipt.contains("draft → awaiting_approval by plugin-tool"),
        "台账 actor 应恒记 plugin-tool：{receipt}"
    );
}

async fn seed_spec_at(slug: &str, status: &str) -> support::TestSession {
    let (session, _key) = seed_spec(slug).await;
    let mut args = create_args(slug);
    match status {
        "awaiting_approval" => args["to"] = json!("awaiting_approval"),
        "awaiting_acceptance" => {
            for to in [
                "awaiting_approval",
                "approved",
                "in_progress",
                "awaiting_acceptance",
            ] {
                args["to"] = json!(to);
                call_tool(&session, "transition_spec", args.clone())
                    .await
                    .unwrap_or_else(|e| panic!("铺态流转 {to} 失败：{e:?}"));
            }
            return session;
        }
        other => panic!("未知铺态：{other}"),
    }
    call_tool(&session, "transition_spec", args)
        .await
        .unwrap_or_else(|e| panic!("铺态流转失败：{e:?}"));
    session
}

fn transition_args(session: &support::TestSession, slug: &str, to: &str) -> Value {
    json!({
        "slug": slug,
        "to": to,
        "project_path": session.project_root.to_string_lossy(),
    })
}

async fn query_status(session: &support::TestSession, slug: &str) -> String {
    call_tool(
        session,
        "query_spec",
        json!({
            "slug": slug,
            "project_path": session.project_root.to_string_lossy(),
        }),
    )
    .await
    .expect("query_spec 应成功")
}

#[tokio::test]
async fn human_only_edges_are_rejected_with_explicit_errors() {
    let session = seed_spec_at("human", "awaiting_acceptance").await;
    let err = call_tool(
        &session,
        "transition_spec",
        transition_args(&session, "human", "completed"),
    )
    .await
    .expect_err("待验收→已完成应拒绝");
    assert_eq!(err.code, "ERR_SPEC_HUMAN_ONLY_EDGE", "{err:?}");
    assert_eq!(err.data["from"], "awaiting_acceptance");
    assert_eq!(err.data["to"], "completed");
    let err = call_tool(
        &session,
        "transition_spec",
        transition_args(&session, "human", "discarded"),
    )
    .await
    .expect_err("任意非终态→已废弃应拒绝");
    assert_eq!(err.code, "ERR_SPEC_HUMAN_ONLY_EDGE", "{err:?}");
    ui_transition(
        &session,
        "human",
        forge_spec::machines::SpecStatus::Discarded,
        "夹具：界面废弃",
    );
    let err = call_tool(
        &session,
        "transition_spec",
        transition_args(&session, "human", "draft"),
    )
    .await
    .expect_err("已废弃→草稿恢复应拒绝");
    assert_eq!(err.code, "ERR_SPEC_HUMAN_ONLY_EDGE", "{err:?}");
    let receipt = query_status(&session, "human").await;
    assert!(
        receipt.contains("（已废弃）"),
        "拒绝后状态不得漂移：{receipt}"
    );
}

#[tokio::test]
async fn note_required_edges_reject_without_note_and_pass_with_note() {
    let session = seed_spec_at("return", "awaiting_approval").await;
    let err = call_tool(
        &session,
        "transition_spec",
        transition_args(&session, "return", "draft"),
    )
    .await
    .expect_err("退回草稿缺理由应拒绝");
    assert_eq!(err.code, "ERR_SPEC_REJECT_NOTE_REQUIRED", "{err:?}");
    let mut with_note = transition_args(&session, "return", "draft");
    with_note["note"] = json!("评审未过，退回补齐");
    let receipt = call_tool(&session, "transition_spec", with_note)
        .await
        .expect("附理由退回应放行");
    assert!(receipt.contains("当前阶段：草稿"), "{receipt}");

    let session = seed_spec_at("redo", "awaiting_acceptance").await;
    let err = call_tool(
        &session,
        "transition_spec",
        transition_args(&session, "redo", "in_progress"),
    )
    .await
    .expect_err("退回进行中缺理由应拒绝");
    assert_eq!(err.code, "ERR_SPEC_REJECT_NOTE_REQUIRED", "{err:?}");
    let mut with_note = transition_args(&session, "redo", "in_progress");
    with_note["note"] = json!("验收发现问题，退回修正");
    let receipt = call_tool(&session, "transition_spec", with_note)
        .await
        .expect("附理由退回应放行");
    assert!(receipt.contains("当前阶段：实现中"), "{receipt}");
}

#[tokio::test]
async fn query_and_list_read_tools_return_receipts() {
    let (session, _key) = seed_spec("read").await;
    let receipt = call_tool(
        &session,
        "query_spec",
        json!({
            "slug": "read",
            "include": ["goals", "transitions"],
            "project_path": session.project_root.to_string_lossy(),
        }),
    )
    .await
    .expect("query_spec 应成功");
    assert!(receipt.contains("已查询 Spec：read"), "{receipt}");
    assert!(
        receipt.contains("AC: 目标一完成"),
        "目标判据应回执：{receipt}"
    );
    let receipt = call_tool(
        &session,
        "list_specs",
        json!({ "project_path": session.project_root.to_string_lossy() }),
    )
    .await
    .expect("list_specs 应成功");
    assert!(receipt.contains("- read [draft]"), "{receipt}");
}

#[tokio::test]
async fn unknown_spec_returns_structured_not_found() {
    let session = session();
    let err = call_tool(
        &session,
        "query_spec",
        json!({ "slug": "ghost", "project_path": session.project_root.to_string_lossy() }),
    )
    .await
    .expect_err("缺席 spec 应拒绝");
    assert_eq!(err.code, "ERR_SPEC_NOT_FOUND", "{err:?}");
}

#[tokio::test]
async fn transition_receipt_stage_takes_service_returned_terminal_state() {
    // 批准连跳的同事务两跳由 forge-spec 测试钉住，本处仅核对回执取服务返回的终态快照。
    let (session, _key) = seed_spec("chain").await;
    call_tool(
        &session,
        "transition_spec",
        transition_args(&session, "chain", "awaiting_approval"),
    )
    .await
    .expect("送审应成功");
    let args = transition_args(&session, "chain", "approved");
    let receipt = call_tool(&session, "transition_spec", args)
        .await
        .expect("批准应成功");
    assert!(receipt.contains("当前阶段：已批准"), "{receipt}");
}

#[tokio::test]
async fn poisoned_service_lock_maps_to_structured_error_and_skips_execution() {
    let guard = tempfile::tempdir().expect("临时目录创建失败");
    let forge_home = guard.path().join("forge-home");
    forge_spec::service::SpecService::open(&forge_home, &support::TestClock).expect("预建库失败");
    let service =
        forge_spec::service::SpecService::open(&forge_home, &support::TestClock).expect("开库失败");
    let db = forge_mcp::db::BlockingDb::new(service);
    let err = db
        .call::<(), ForgeMcpError>(|_| panic!("持锁线程 panic"))
        .await
        .expect_err("panic 应经 blocking 层上抛");
    assert_eq!(err.code, "ERR_MCP_BLOCKING_CALL", "{err:?}");
    let err = db
        .call(|_service| Ok::<(), ForgeMcpError>(()))
        .await
        .expect_err("锁中毒应报错而非恢复执行");
    assert_eq!(err.code, "ERR_MCP_LOCK_POISONED", "{err:?}");
}

fn project_arg(session: &support::TestSession) -> Value {
    json!(session.project_root.to_string_lossy())
}

async fn seed_roadmap_with_milestone(roadmap_slug: &str) -> (support::TestSession, String, String) {
    let session = session();
    let receipt = call_tool(
        &session,
        "create_roadmap",
        json!({
            "slug": roadmap_slug,
            "title": format!("路线图 {roadmap_slug}"),
            "project_path": project_arg(&session),
        }),
    )
    .await
    .expect("create_roadmap 应成功");
    assert!(receipt.contains("当前阶段：待开始"), "{receipt}");
    let receipt = call_tool(
        &session,
        "create_milestone",
        json!({
            "roadmap_slug": roadmap_slug,
            "title": "里程碑一",
            "project_path": project_arg(&session),
        }),
    )
    .await
    .expect("create_milestone 应成功");
    assert!(receipt.contains("当前阶段：进行中"), "{receipt}");
    let milestone_id = receipt
        .lines()
        .find_map(|line| line.strip_prefix("- id: "))
        .expect("回执应携带 milestone id")
        .to_owned();
    (session, roadmap_slug.to_owned(), milestone_id)
}

async fn seed_milestone_at_awaiting_acceptance(
    roadmap_slug: &str,
) -> (support::TestSession, String, String) {
    let (session, slug, milestone_id) = seed_roadmap_with_milestone(roadmap_slug).await;
    call_tool(
        &session,
        "transition_milestone",
        json!({
            "roadmap_slug": slug,
            "milestone_id": milestone_id,
            "to": "awaiting_acceptance",
            "project_path": project_arg(&session),
        }),
    )
    .await
    .expect("里程碑送验收应成功");
    (session, slug, milestone_id)
}

#[tokio::test]
async fn milestone_awaiting_acceptance_receipt_gives_accurate_next_step_hint() {
    let (session, slug, milestone_id) = seed_roadmap_with_milestone("hint-m").await;
    let receipt = call_tool(
        &session,
        "transition_milestone",
        json!({
            "roadmap_slug": slug,
            "milestone_id": milestone_id,
            "to": "awaiting_acceptance",
            "project_path": project_arg(&session),
        }),
    )
    .await
    .expect("里程碑送验收应成功");
    assert!(
        receipt.contains("完成需用户决定"),
        "指引应写明完成需用户决定：{receipt}"
    );
    assert!(
        receipt.contains("退回") && receipt.contains("附理由"),
        "指引应写明退回可经工具执行但须附理由：{receipt}"
    );
    assert!(
        !receipt.contains("人工专属，请由用户在对话中明确决定"),
        "不得把退回也说成人工专属：{receipt}"
    );
    let receipt = call_tool(
        &session,
        "transition_milestone",
        json!({
            "roadmap_slug": slug,
            "milestone_id": milestone_id,
            "to": "in_progress",
            "note": "验收发现问题，退回修正",
            "project_path": project_arg(&session),
        }),
    )
    .await
    .expect("附理由退回应放行");
    assert!(receipt.contains("当前阶段：进行中"), "{receipt}");
}

#[tokio::test]
async fn roadmap_awaiting_acceptance_receipt_gives_accurate_next_step_hint() {
    let (session, slug, _milestone_id) = seed_roadmap_with_milestone("hint-rm").await;
    let receipt = call_tool(
        &session,
        "transition_roadmap",
        json!({
            "roadmap_slug": slug,
            "to": "awaiting_acceptance",
            "project_path": project_arg(&session),
        }),
    )
    .await
    .expect("路线图送验应成功");
    assert!(
        receipt.contains("完成需用户决定"),
        "指引应写明完成需用户决定：{receipt}"
    );
    assert!(
        receipt.contains("退回") && receipt.contains("附理由"),
        "指引应写明退回可经工具执行但须附理由：{receipt}"
    );
    assert!(
        !receipt.contains("人工专属，请由用户在对话中明确决定"),
        "不得把退回也说成人工专属：{receipt}"
    );
    let receipt = call_tool(
        &session,
        "transition_roadmap",
        json!({
            "roadmap_slug": slug,
            "to": "in_progress",
            "note": "验收发现问题，退回修正",
            "project_path": project_arg(&session),
        }),
    )
    .await
    .expect("附理由退回应放行");
    assert!(receipt.contains("当前阶段：进行中"), "{receipt}");
}

#[tokio::test]
async fn spec_awaiting_acceptance_receipt_gives_accurate_next_step_hint() {
    let (session, _key) = seed_spec("hint-sp").await;
    let mut args = create_args("hint-sp");
    args["project_path"] = json!(session.project_root.to_string_lossy());
    let mut receipt = String::new();
    for to in [
        "awaiting_approval",
        "approved",
        "in_progress",
        "awaiting_acceptance",
    ] {
        args["to"] = json!(to);
        receipt = call_tool(&session, "transition_spec", args.clone())
            .await
            .unwrap_or_else(|e| panic!("铺态流转 {to} 失败：{e:?}"));
    }
    assert!(
        receipt.contains("完成需用户决定"),
        "指引应写明完成需用户决定：{receipt}"
    );
    assert!(
        receipt.contains("退回") && receipt.contains("附理由"),
        "指引应写明退回可经工具执行但须附理由：{receipt}"
    );
    assert!(
        !receipt.contains("人工专属，请由用户在对话中明确决定"),
        "不得把退回也说成人工专属：{receipt}"
    );
}

#[tokio::test]
async fn roadmap_receipts_and_query_flow() {
    let (session, slug, milestone_id) = seed_roadmap_with_milestone("flow-rm").await;
    let receipt = call_tool(
        &session,
        "list_roadmaps",
        json!({ "project_path": project_arg(&session) }),
    )
    .await
    .expect("list_roadmaps 应成功");
    assert!(receipt.contains("- flow-rm [in_progress]"), "{receipt}");
    let receipt = call_tool(
        &session,
        "query_roadmap",
        json!({
            "slug": slug,
            "include": ["achievement"],
            "project_path": project_arg(&session),
        }),
    )
    .await
    .expect("query_roadmap 应成功");
    assert!(receipt.contains("已查询 Roadmap：flow-rm"), "{receipt}");
    assert!(receipt.contains("#1 里程碑一"), "{receipt}");
    let receipt = call_tool(
        &session,
        "list_milestones",
        json!({
            "roadmap_slug": slug,
            "project_path": project_arg(&session),
        }),
    )
    .await
    .expect("list_milestones 应成功");
    assert!(receipt.contains(&format!("id={milestone_id}")), "{receipt}");
    let receipt = call_tool(
        &session,
        "query_milestone",
        json!({
            "roadmap_slug": slug,
            "milestone_id": milestone_id,
            "include": ["specs", "achievement"],
            "project_path": project_arg(&session),
        }),
    )
    .await
    .expect("query_milestone 应成功");
    assert!(
        receipt.contains("已查询 Milestone：#1 里程碑一"),
        "{receipt}"
    );
    assert!(receipt.contains("- achievement: in progress"), "{receipt}");
}

#[tokio::test]
async fn unknown_roadmap_and_milestone_return_structured_errors() {
    let session = session();
    let err = call_tool(
        &session,
        "query_roadmap",
        json!({ "slug": "ghost", "project_path": project_arg(&session) }),
    )
    .await
    .expect_err("缺席 roadmap 应拒绝");
    assert_eq!(err.code, "ERR_SPEC_ROADMAP_UNKNOWN", "{err:?}");
    let (session, slug, _id) = seed_roadmap_with_milestone("ghost-rm").await;
    let err = call_tool(
        &session,
        "query_milestone",
        json!({
            "roadmap_slug": slug,
            "milestone_id": "00000000-0000-0000-0000-000000000000",
            "project_path": project_arg(&session),
        }),
    )
    .await
    .expect_err("缺席 milestone 应拒绝");
    assert_eq!(err.code, "ERR_SPEC_MILESTONE_UNKNOWN", "{err:?}");
}

#[tokio::test]
async fn objective_human_only_edges_are_rejected() {
    let (session, slug, milestone_id) = seed_milestone_at_awaiting_acceptance("human-m").await;
    let err = call_tool(
        &session,
        "transition_milestone",
        json!({
            "roadmap_slug": slug,
            "milestone_id": milestone_id,
            "to": "completed",
            "project_path": project_arg(&session),
        }),
    )
    .await
    .expect_err("里程碑待验收→已完成应拒绝");
    assert_eq!(err.code, "ERR_SPEC_HUMAN_ONLY_EDGE", "{err:?}");
    assert_eq!(err.data["from"], "awaiting_acceptance");
    assert_eq!(err.data["to"], "completed");

    let receipt = call_tool(
        &session,
        "transition_roadmap",
        json!({
            "roadmap_slug": slug,
            "to": "awaiting_acceptance",
            "project_path": project_arg(&session),
        }),
    )
    .await
    .expect("路线图送验收（机械边）应放行");
    assert!(receipt.contains("当前阶段：待验收"), "{receipt}");
    let err = call_tool(
        &session,
        "transition_roadmap",
        json!({
            "roadmap_slug": slug,
            "to": "completed",
            "project_path": project_arg(&session),
        }),
    )
    .await
    .expect_err("路线图待验收→已完成应拒绝");
    assert_eq!(err.code, "ERR_SPEC_HUMAN_ONLY_EDGE", "{err:?}");

    let receipt = call_tool(
        &session,
        "query_roadmap",
        json!({ "slug": slug, "project_path": project_arg(&session) }),
    )
    .await
    .expect("query_roadmap 应成功");
    assert!(receipt.contains("[awaiting_acceptance]"), "{receipt}");
}

#[tokio::test]
async fn objective_note_required_edges_reject_without_note_and_pass_with_note() {
    let (session, slug, milestone_id) = seed_milestone_at_awaiting_acceptance("return-m").await;
    let err = call_tool(
        &session,
        "transition_milestone",
        json!({
            "roadmap_slug": slug,
            "milestone_id": milestone_id,
            "to": "in_progress",
            "project_path": project_arg(&session),
        }),
    )
    .await
    .expect_err("里程碑退回缺理由应拒绝");
    assert_eq!(err.code, "ERR_SPEC_REJECT_NOTE_REQUIRED", "{err:?}");
    let receipt = call_tool(
        &session,
        "transition_milestone",
        json!({
            "roadmap_slug": slug,
            "milestone_id": milestone_id,
            "to": "in_progress",
            "note": "验收发现问题，退回修正",
            "project_path": project_arg(&session),
        }),
    )
    .await
    .expect("里程碑附理由退回应放行");
    assert!(receipt.contains("当前阶段：进行中"), "{receipt}");

    call_tool(
        &session,
        "transition_roadmap",
        json!({
            "roadmap_slug": slug,
            "to": "awaiting_acceptance",
            "project_path": project_arg(&session),
        }),
    )
    .await
    .expect("路线图送验收应成功");
    let err = call_tool(
        &session,
        "transition_roadmap",
        json!({
            "roadmap_slug": slug,
            "to": "in_progress",
            "project_path": project_arg(&session),
        }),
    )
    .await
    .expect_err("路线图退回缺理由应拒绝");
    assert_eq!(err.code, "ERR_SPEC_REJECT_NOTE_REQUIRED", "{err:?}");
    let receipt = call_tool(
        &session,
        "transition_roadmap",
        json!({
            "roadmap_slug": slug,
            "to": "in_progress",
            "note": "整体验收发现问题，退回修正",
            "project_path": project_arg(&session),
        }),
    )
    .await
    .expect("路线图附理由退回应放行");
    assert!(
        receipt.contains("从「待验收」流转到「进行中」"),
        "{receipt}"
    );
}

#[tokio::test]
async fn move_milestone_reorders_and_rejects_bad_anchor() {
    let (session, slug, first_id) = seed_roadmap_with_milestone("move-rm").await;
    let second = call_tool(
        &session,
        "create_milestone",
        json!({
            "roadmap_slug": slug,
            "title": "里程碑二",
            "project_path": project_arg(&session),
        }),
    )
    .await
    .expect("第二个里程碑应创建");
    let second_id = second
        .lines()
        .find_map(|line| line.strip_prefix("- id: "))
        .expect("回执应携带 milestone id")
        .to_owned();
    let err = call_tool(
        &session,
        "move_milestone",
        json!({
            "roadmap_slug": slug,
            "milestone_id": second_id,
            "before": first_id,
            "after": first_id,
            "project_path": project_arg(&session),
        }),
    )
    .await
    .expect_err("before/after 双给应拒绝");
    assert_eq!(err.code, "ERR_TOOL_ARGS_INVALID", "{err:?}");
    let receipt = call_tool(
        &session,
        "move_milestone",
        json!({
            "roadmap_slug": slug,
            "milestone_id": second_id,
            "before": first_id,
            "project_path": project_arg(&session),
        }),
    )
    .await
    .expect("move_milestone 应成功");
    assert!(receipt.contains(&format!("- #1 {second_id}")), "{receipt}");
    assert!(receipt.contains(&format!("- #2 {first_id}")), "{receipt}");
}

type ToolErr = support::ToolError;

async fn call_restore(session: &support::TestSession, args: Value) -> Result<Value, ToolErr> {
    let receipt = call_tool(session, "restore_context", args).await?;
    serde_json::from_str(&receipt)
        .map_err(|e| panic!("restore_context 回执应为 JSON：{e}（{receipt}）"))
}

#[tokio::test]
async fn restore_context_returns_doc_goals_transitions_and_roadmap_position() {
    let (session, _slug, milestone_id) = seed_roadmap_with_milestone("ctx-rm").await;
    let mut args = create_args("ctx");
    args["doc_content"] = json!("# 规格 ctx\n\n## 现场正文标记 restore-doc-marker\n");
    args["milestone_id"] = json!(milestone_id);
    args["project_path"] = json!(session.project_root.to_string_lossy());
    call_tool(&session, "create_spec", args)
        .await
        .expect("create_spec 应成功");
    call_tool(
        &session,
        "transition_spec",
        transition_args(&session, "ctx", "awaiting_approval"),
    )
    .await
    .expect("送审应成功");
    let value = call_restore(
        &session,
        json!({
            "slug": "ctx",
            "project_path": project_arg(&session),
        }),
    )
    .await
    .expect("restore_context 应成功");
    assert_eq!(value["spec"]["slug"], "ctx");
    assert_eq!(value["spec"]["specStatus"], "awaiting_approval");
    assert_eq!(value["spec"]["title"], "规格 ctx");
    assert_eq!(value["doc"]["relPath"], ".forge/specs/ctx/spec.md");
    let content = value["doc"]["content"]
        .as_str()
        .expect("doc.content 应为字符串");
    assert!(content.contains("restore-doc-marker"), "{content}");
    assert_eq!(value["goals"][0]["goalSeq"], 1);
    assert_eq!(value["goals"][0]["title"], "目标一");
    assert_eq!(value["goals"][0]["acs"][0]["criterion"], "目标一完成");
    assert_eq!(value["goals"][0]["acs"][0]["state"], "pending");
    let transitions = value["transitions"]
        .as_array()
        .expect("transitions 应为数组");
    assert_eq!(transitions.len(), 1);
    assert_eq!(transitions[0]["from"], "draft");
    assert_eq!(transitions[0]["to"], "awaiting_approval");
    assert_eq!(transitions[0]["actor"], "plugin-tool");
    assert_eq!(value["roadmap"]["roadmapSlug"], "ctx-rm");
    assert_eq!(value["roadmap"]["roadmapStatus"], "in_progress");
    assert_eq!(value["roadmap"]["milestoneId"], milestone_id);
    assert_eq!(value["roadmap"]["milestoneSeq"], 1);
    assert_eq!(value["roadmap"]["milestoneTitle"], "里程碑一");
    assert_eq!(value["roadmap"]["seqInRoadmap"], 1);
    assert_eq!(value["roadmap"]["milestoneCount"], 1);
    assert_eq!(
        value["next"],
        "派子代理评审（用户要求时执行）；用户审阅后批准：transition_spec to=approved（Goals 全 completed 时自动连跳待验收），或按用户显式指令驳回（须附理由）"
    );
}

#[tokio::test]
async fn restore_context_unlinked_spec_has_null_roadmap_and_unknown_slug_rejected() {
    let (session, _key) = seed_spec("solo").await;
    let value = call_restore(
        &session,
        json!({
            "slug": "solo",
            "project_path": project_arg(&session),
        }),
    )
    .await
    .expect("restore_context 应成功");
    assert_eq!(value["roadmap"], Value::Null, "未挂链 roadmap 应为 null");
    assert!(
        value["doc"]["content"]
            .as_str()
            .is_some_and(|c| !c.is_empty()),
        "已登记文档应带正文：{}",
        value["doc"]
    );
    let err = call_restore(
        &session,
        json!({
            "slug": "ghost",
            "project_path": project_arg(&session),
        }),
    )
    .await
    .expect_err("缺席 spec 应拒绝");
    assert_eq!(err.code, "ERR_SPEC_NOT_FOUND", "{err:?}");
}

async fn call_dir(
    session: &support::TestSession,
    name: &str,
    args: Value,
) -> Result<Value, ToolErr> {
    let receipt = call_tool(session, name, args).await?;
    serde_json::from_str(&receipt).map_err(|e| panic!("{name} 回执应为 JSON：{e}（{receipt}）"))
}

fn dir_row<'v>(value: &'v Value, dir_key: &str) -> &'v Value {
    value["paths"]
        .as_array()
        .expect("paths 应为数组")
        .iter()
        .find(|p| p["dirKey"] == dir_key)
        .unwrap_or_else(|| panic!("缺 {dir_key} 行"))
}

// Windows canonicalize 带 `\\?\` 前缀，双侧统一去前缀并归一分隔符后比对。
fn assert_dir(actual: &Value, expected: &Path) {
    let norm = |p: &str| {
        p.trim_start_matches(r"\\?\")
            .replace('\\', "/")
            .trim_end_matches('/')
            .to_owned()
    };
    let actual = actual.as_str().expect("dir 应为字符串");
    assert_eq!(
        norm(actual),
        norm(&expected.to_string_lossy()),
        "解析路径不一致：{actual}"
    );
}

#[tokio::test]
async fn forge_dirs_lists_all_twelve_keys_with_resolved_paths() {
    let session = session();
    let value = call_dir(
        &session,
        "forge_dirs",
        json!({ "project_path": project_arg(&session) }),
    )
    .await
    .expect("forge_dirs 应成功");
    assert_eq!(value["ok"], true);
    let paths = value["paths"].as_array().expect("paths 应为数组");
    assert_eq!(paths.len(), 12, "注册表恰十二键：{value}");
    assert_dir(&dir_row(&value, "forge.home")["dir"], &session.forge_home);
    assert_dir(
        &dir_row(&value, "capabilities.home")["dir"],
        &session.forge_home.join("capabilities"),
    );
    assert_dir(
        &dir_row(&value, "project.probes_dir")["dir"],
        &session.project_root.join(".forge/probes"),
    );
    assert_dir(
        &dir_row(&value, "project.tmp_dir")["dir"],
        &session.project_root.join(".forge/tmp"),
    );
    let spec_dir = dir_row(&value, "spec.dir");
    assert_eq!(spec_dir["dir"], Value::Null);
    assert_eq!(spec_dir["params"], json!(["slug"]));
    let dossier = dir_row(&value, "spec.dossier_dir");
    assert_eq!(dossier["dir"], Value::Null);
    assert_eq!(dossier["params"], json!(["slug", "localId"]));
    let task_dir = dir_row(&value, "task_loop.task_dir");
    assert_eq!(task_dir["dir"], Value::Null);
    assert_eq!(task_dir["params"], json!(["slug", "localId"]));
}

#[tokio::test]
async fn forge_dirs_without_project_path_uses_server_process_cwd() {
    let session = session();
    let value = call_dir(&session, "forge_dirs", json!({}))
        .await
        .expect("forge_dirs 应成功");
    assert_dir(
        &dir_row(&value, "project.docs_dir")["dir"],
        &session.project_root.join(".forge/docs"),
    );
}

#[tokio::test]
async fn forge_dirs_single_key_lookup_and_unknown_key_rejected() {
    let session = session();
    let value = call_dir(
        &session,
        "forge_dirs",
        json!({ "dirKey": "spec.dir", "project_path": project_arg(&session) }),
    )
    .await
    .expect("单键查询应成功");
    let paths = value["paths"].as_array().expect("paths 应为数组");
    assert_eq!(paths.len(), 1);
    assert_eq!(paths[0]["dirKey"], "spec.dir");
    let err = call_tool(
        &session,
        "forge_dirs",
        json!({ "dirKey": "nope", "project_path": project_arg(&session) }),
    )
    .await
    .expect_err("未知 dirKey 应拒绝");
    assert_eq!(err.code, "ERR_DIR_PATH_INVALID", "{err:?}");
    assert!(
        err.message.contains("legal keys"),
        "拒绝应点名合法键集：{err}"
    );
}

#[tokio::test]
async fn forge_resolve_path_resolves_spec_dir_and_dossier_dir() {
    let session = session();
    let value = call_dir(
        &session,
        "forge_resolve_path",
        json!({ "dest": "spec.dir", "slug": "alpha", "project_path": project_arg(&session) }),
    )
    .await
    .expect("spec.dir 解析应成功");
    assert_eq!(value["ok"], true);
    assert_eq!(value["dest"], "spec.dir");
    assert_eq!(value["params"], json!({ "slug": "alpha" }));
    assert_dir(
        &value["dir"],
        &session.project_root.join(".forge/specs/alpha"),
    );
    let value = call_dir(
        &session,
        "forge_resolve_path",
        json!({
            "dest": "spec.dossier_dir",
            "slug": "alpha",
            "localId": "12",
            "project_path": project_arg(&session),
        }),
    )
    .await
    .expect("spec.dossier_dir 解析应成功");
    assert_dir(
        &value["dir"],
        &session.project_root.join(".forge/specs/alpha/issues/12"),
    );
}

#[tokio::test]
async fn forge_resolve_path_isolates_task_dir_by_slug_and_publishes_dest_schema() {
    let session = session();
    let alpha_task = call_dir(
        &session,
        "forge_resolve_path",
        json!({
            "dest": "task_loop.task_dir",
            "slug": "alpha",
            "localId": "fix-2",
            "project_path": project_arg(&session),
        }),
    )
    .await
    .expect("task_loop.task_dir 解析应成功");
    assert_eq!(
        alpha_task["params"],
        json!({ "slug": "alpha", "localId": "fix-2" })
    );
    let beta_task = call_dir(
        &session,
        "forge_resolve_path",
        json!({
            "dest": "task_loop.task_dir",
            "slug": "beta",
            "localId": "fix-2",
            "project_path": project_arg(&session),
        }),
    )
    .await
    .expect("不同容器同 localId 解析应成功");
    let runtime_dir = dir_row(
        &call_dir(
            &session,
            "forge_dirs",
            json!({ "dirKey": "task_loop.runtime_dir", "project_path": project_arg(&session) }),
        )
        .await
        .expect("task_loop.runtime_dir 查询应成功"),
        "task_loop.runtime_dir",
    )["dir"]
        .as_str()
        .expect("runtime_dir 应为字符串")
        .to_owned();
    assert_dir(
        &alpha_task["dir"],
        &std::path::PathBuf::from(&runtime_dir)
            .join("alpha")
            .join("fix-2"),
    );
    assert_dir(
        &beta_task["dir"],
        &std::path::PathBuf::from(&runtime_dir)
            .join("beta")
            .join("fix-2"),
    );
    assert_ne!(alpha_task["dir"], beta_task["dir"]);

    let tools = session
        .client
        .list_tools(None)
        .await
        .expect("list_tools 应成功")
        .tools;
    let resolve_tool = tools
        .iter()
        .find(|t| t.name == "forge_resolve_path")
        .expect("forge_resolve_path 工具应存在");
    let dest_desc = resolve_tool.input_schema["properties"]["dest"]["description"]
        .as_str()
        .expect("dest description 应为字符串");
    assert!(
        dest_desc.contains("task_loop.task_dir (requires: slug, localId)"),
        "dest schema 描述应包含 task_loop.task_dir：{dest_desc}"
    );
}

#[tokio::test]
async fn forge_resolve_path_rejects_unknown_dest_missing_params_and_bad_params() {
    let session = session();
    let err = call_tool(
        &session,
        "forge_resolve_path",
        json!({ "dest": "project.tmp_dir", "project_path": project_arg(&session) }),
    )
    .await
    .expect_err("无参键不是合法 dest 应拒绝");
    assert_eq!(err.code, "ERR_DIR_PATH_INVALID", "{err:?}");
    let err = call_tool(
        &session,
        "forge_resolve_path",
        json!({ "dest": "ghost.key", "project_path": project_arg(&session) }),
    )
    .await
    .expect_err("未知 dest 应拒绝");
    assert_eq!(err.code, "ERR_DIR_PATH_INVALID", "{err:?}");
    let err = call_tool(
        &session,
        "forge_resolve_path",
        json!({ "dest": "spec.dossier_dir", "slug": "alpha", "project_path": project_arg(&session) }),
    )
    .await
    .expect_err("缺 localId 应拒绝");
    assert_eq!(err.code, "ERR_DIR_PATH_INVALID", "{err:?}");
    assert!(err.message.contains("missing: localId"), "{err}");
    let err = call_tool(
        &session,
        "forge_resolve_path",
        json!({ "dest": "task_loop.task_dir", "localId": "fix-2", "project_path": project_arg(&session) }),
    )
    .await
    .expect_err("task_loop.task_dir 缺 slug 应拒绝");
    assert_eq!(err.code, "ERR_DIR_PATH_INVALID", "{err:?}");
    assert!(err.message.contains("missing: slug"), "{err}");
    let err = call_tool(
        &session,
        "forge_resolve_path",
        json!({ "dest": "spec.dir", "slug": "../escape", "project_path": project_arg(&session) }),
    )
    .await
    .expect_err("含 .. 的参数应拒绝");
    assert_eq!(err.code, "ERR_DIR_PATH_INVALID", "{err:?}");
}

#[tokio::test]
async fn schedule_tools_create_update_stop_round_trip() {
    let session = session();
    let project_path = session.project_root.to_string_lossy().into_owned();
    let receipt = call_tool(
        &session,
        "create_schedule",
        json!({ "slugs": ["alpha", "beta"], "project_path": project_path }),
    )
    .await
    .expect("create_schedule 应成功");
    assert!(
        receipt.contains("✓ 编排链已创建（共 2 个容器）"),
        "{receipt}"
    );
    assert!(receipt.contains("执行顺序：alpha → beta"), "{receipt}");
    assert!(receipt.contains("已完成节点：无"), "{receipt}");
    assert!(receipt.contains("当前链头：alpha"), "{receipt}");
    assert!(
        receipt.contains("claim_task(slug=\"alpha\")"),
        "下一步应指向链头领取：{receipt}"
    );

    let receipt = call_tool(
        &session,
        "update_schedule",
        json!({
            "append": ["gamma"],
            "remove": ["beta"],
            "project_path": project_path,
        }),
    )
    .await
    .expect("update_schedule 应成功");
    assert!(
        receipt.contains("✓ 编排链已更新（共 2 个容器）"),
        "{receipt}"
    );
    assert!(receipt.contains("执行顺序：alpha → gamma"), "{receipt}");

    let err = call_tool(
        &session,
        "update_schedule",
        json!({ "project_path": project_path }),
    )
    .await
    .expect_err("append 与 remove 皆空应拒绝");
    assert_eq!(err.code, "ERR_TOOL_ARGS_INVALID", "{err:?}");

    let err = call_tool(
        &session,
        "create_schedule",
        json!({ "slugs": [], "project_path": project_path }),
    )
    .await
    .expect_err("空清单应拒绝");
    assert_eq!(err.code, "ERR_SCHEDULE_EMPTY", "{err:?}");

    let receipt = call_tool(
        &session,
        "stop_schedule",
        json!({ "reason": "插队修复线上缺陷", "project_path": project_path }),
    )
    .await
    .expect("stop_schedule 应成功");
    assert!(receipt.contains("✓ 编排链已停止"), "{receipt}");
    assert!(receipt.contains("停链原因：插队修复线上缺陷"), "{receipt}");
    assert!(receipt.contains("编排门已解除"), "{receipt}");

    let err = call_tool(
        &session,
        "stop_schedule",
        json!({ "reason": "再次停止", "project_path": project_path }),
    )
    .await
    .expect_err("无开链时停止应拒绝");
    assert_eq!(err.code, "ERR_SCHEDULE_CLOSED", "{err:?}");

    let err = call_tool(
        &session,
        "update_schedule",
        json!({ "append": ["delta"], "project_path": project_path }),
    )
    .await
    .expect_err("关链后更新应拒绝");
    assert_eq!(err.code, "ERR_SCHEDULE_CLOSED", "{err:?}");

    let err = call_tool(
        &session,
        "stop_schedule",
        json!({ "reason": "   ", "project_path": project_path }),
    )
    .await
    .expect_err("空白原因应拒绝");
    assert_eq!(err.code, "ERR_REASON_REQUIRED", "{err:?}");
}

#[tokio::test]
async fn update_spec_recomputes_goal_advance_for_settlements_missed_by_linkage() {
    let (session, _key) = seed_spec("advance").await;
    let project_path = session.project_root.to_string_lossy().to_string();
    let receipt = settle_single_task_goal(&session, &project_path).await;
    assert!(
        receipt.contains("✓ 结算完成：advance/1 → completed"),
        "单任务结算应完成：{receipt}"
    );
    assert_eq!(
        goal_status_of_db(&session),
        "auto_reviewing",
        "单任务 Goal 须在同一次结算里经 start 进到复核"
    );

    assert_eq!(
        regress_goal_to_in_progress(&session),
        1,
        "结算后目标应已进入复核"
    );
    let receipt = call_tool(
        &session,
        "update_spec",
        json!({ "slug": "advance", "title": "规格 advance（改）", "project_path": project_path }),
    )
    .await
    .expect("update_spec 应成功");
    assert!(
        receipt.contains("in_progress → auto_reviewing"),
        "写动作须按 AC 投影重算目标：{receipt}"
    );
    assert_eq!(goal_status_of_db(&session), "auto_reviewing");

    let receipt = call_tool(
        &session,
        "update_spec",
        json!({ "slug": "advance", "title": "规格 advance（再改）", "project_path": project_path }),
    )
    .await
    .expect("update_spec 应成功");
    assert!(
        !receipt.contains("→ auto_reviewing"),
        "无变化时不重复通报：{receipt}"
    );
}

#[tokio::test]
async fn submit_task_persists_key_decisions_and_notes_to_settlement_read_face() {
    let session = session();
    let project_path = session.project_root.to_string_lossy().to_string();
    let extra_of = |slug: &str| match slug {
        "settle-kd" => json!({ "key_decisions": ["决策一", "决策二"], "notes": "补充说明" }),
        _ => json!({}),
    };
    for slug in ["settle-kd", "settle-plain"] {
        let task = json!({
            "local_id": "1",
            "title": format!("任务 {slug}"),
            "expert": "rust-dev",
            "tiers": ["chore"],
            "acceptance_criteria": ["判据甲达成"],
        });
        call_tool(
            &session,
            "add_tasks",
            json!({ "slug": slug, "tasks": [task], "project_path": project_path }),
        )
        .await
        .expect("建卡应成功");
        call_tool(
            &session,
            "claim_task",
            json!({ "slug": slug, "project_path": project_path, "session_id": "claude-code:mcp-contract" }),
        )
        .await
        .expect("领取应成功");
        let mut settle_args = json!({
            "slug": slug,
            "local_id": "1",
            "result": "success",
            "summary": "已完成",
            "ac_results": [{ "met": true, "evidence": "ok" }],
            "project_path": project_path,
            "session_id": "claude-code:mcp-contract",
        });
        for (key, value) in extra_of(slug).as_object().expect("extra 对象") {
            settle_args[key.as_str()] = value.clone();
        }
        call_tool(&session, "submit_task", settle_args)
            .await
            .expect("结算应成功");
    }
    let key = project_key_of(&session.project_root);
    let conn = forge_task::migrations::open_task_db(
        &session.forge_home.join("db").join("forge").join("forge.db"),
        &support::test_now().format("%Y-%m-%d").to_string(),
    )
    .expect("任务库打开失败");
    let with_fields =
        forge_task::list::task_settlements(&conn, &key, "settle-kd").expect("结算读面");
    assert_eq!(with_fields.len(), 1, "带字段容器应有一行结算读面");
    assert_eq!(
        with_fields[0].key_decisions,
        vec!["决策一".to_owned(), "决策二".to_owned()]
    );
    assert_eq!(with_fields[0].notes.as_deref(), Some("补充说明"));
    let without_fields =
        forge_task::list::task_settlements(&conn, &key, "settle-plain").expect("结算读面");
    assert_eq!(without_fields.len(), 1, "不带字段容器应有一行结算读面");
    assert_eq!(without_fields[0].key_decisions, Vec::<String>::new());
    assert_eq!(without_fields[0].notes, None);
}

async fn settle_single_task_goal(session: &support::TestSession, project_path: &str) -> String {
    for to in ["awaiting_approval", "approved", "in_progress"] {
        call_tool(
            session,
            "transition_spec",
            json!({ "slug": "advance", "to": to, "project_path": project_path }),
        )
        .await
        .expect("流转应成功");
    }
    call_tool(
        session,
        "add_tasks",
        json!({
            "slug": "advance",
            "project_path": project_path,
            "tasks": [{
                "local_id": "1",
                "title": "目标一任务",
                "expert": "rust-dev",
                "tiers": ["internal-api"],
                "acceptance_criteria": ["目标一完成"],
            }],
        }),
    )
    .await
    .expect("建卡应成功");
    std::fs::create_dir_all(session.project_root.join("evidence")).expect("证据目录");
    std::fs::write(
        session.project_root.join("evidence").join("it.rs"),
        b"// evidence",
    )
    .expect("证据落盘");
    call_tool(
        session,
        "claim_task",
        json!({ "slug": "advance", "project_path": project_path, "session_id": "claude-code:mcp-contract" }),
    )
    .await
    .expect("领取应成功");
    call_tool(
        session,
        "submit_task",
        json!({
            "slug": "advance",
            "local_id": "1",
            "result": "success",
            "summary": "已完成",
            "ac_results": [{ "met": true, "evidence": "ok" }],
            "evidence": {
                "face": "public-api",
                "artifacts": ["evidence/it.rs"],
                "tiers": { "integration": ["evidence/it.rs"] },
            },
            "files": { "created": [".forge/docs/note.md"], "modified": [], "removed": [] },
            "commit_hash": "abc123base",
            "project_path": project_path,
            "session_id": "claude-code:mcp-contract",
        }),
    )
    .await
    .expect("结算应成功")
}
fn open_spec_conn(session: &support::TestSession) -> forge_db::SharedConn {
    let clock = support::TestClock;
    let service =
        forge_spec::service::SpecService::open(&session.forge_home, &clock).expect("打开规格库");
    service.shared_conn()
}

fn regress_goal_to_in_progress(session: &support::TestSession) -> usize {
    let conn = open_spec_conn(session);
    let conn = conn.lock().expect("连接锁");
    conn.execute("UPDATE spec_goals SET goal_status = 'in_progress'", [])
        .expect("回退目标状态")
}

fn goal_status_of_db(session: &support::TestSession) -> String {
    let conn = open_spec_conn(session);
    let conn = conn.lock().expect("连接锁");
    conn.query_row("SELECT goal_status FROM spec_goals", [], |row| row.get(0))
        .expect("读目标状态")
}
