//! forge-mcp 契约测试：经 rmcp 进程内传输驱动真实服务。
//!
//! 覆盖：tools/list 清单与 schema、写工具回执尾两行、结构化错误码、
//! 人专边与须附理由边的策略门、台账 actor、公开接口核对落库状态。

#![cfg(test)]

#[cfg(test)]
mod support;

use std::path::Path;

use serde_json::{Value, json};

use support::{call_tool, project_key_of, session, ui_transition};

use forge_mcp::ForgeMcpError;

/// dsh 内置工具名全集：规格六 + 路线图五 + 里程碑六 + restore_context + 目录双工具
/// （顺序 = 注册序）。
const EXPECTED_TOOL_NAMES: [&str; 20] = [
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

/// 建一个规格，返回项目键。
async fn seed_spec(slug: &str) -> (support::TestSession, String) {
    let session = session().await;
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
async fn tools_list_exposes_exactly_the_twenty_builtin_tools() {
    let session = session().await;
    let tools = session
        .client
        .list_tools(None)
        .await
        .expect("tools/list 失败");
    let mut names: Vec<&str> = tools.tools.iter().map(|t| t.name.as_ref()).collect();
    names.sort_unstable();
    let mut expected = EXPECTED_TOOL_NAMES.to_vec();
    expected.sort_unstable();
    assert_eq!(names, expected, "工具清单与 dsh 内置 20 工具不一致");
    // 不含 enter_spec / exit_spec / 派发循环类工具。
    for banned in [
        "enter_spec",
        "exit_spec",
        "dispatch",
        "run_task",
        "task_loop",
    ] {
        assert!(
            !names.iter().any(|n| n.contains(banned)),
            "工具集不应含 {banned} 类工具：{names:?}"
        );
    }
}

#[tokio::test]
async fn tools_list_schema_snapshot_matches_frozen_expectations() {
    let session = session().await;
    let tools = session
        .client
        .list_tools(None)
        .await
        .expect("tools/list 失败");
    for tool in &tools.tools {
        let actual = serde_json::to_value(&tool.input_schema).expect("schema 序列化失败");
        let expected = expected_schema(tool.name.as_ref());
        assert_eq!(
            actual, expected,
            "工具 {} 的 inputSchema 与冻结快照不一致",
            tool.name
        );
    }
}

/// 各工具的冻结 schema 快照（`tests/snapshots/{tool}.json`，schemars 派生形状漂移即红）。
fn expected_schema(name: &str) -> Value {
    let path = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("tests")
        .join("snapshots")
        .join(format!("{name}.json"));
    let raw = std::fs::read_to_string(&path).expect("schema 快照读取失败");
    serde_json::from_str(&raw).expect("schema 快照解析失败")
}

#[tokio::test]
async fn create_spec_writes_receipt_and_persists_row_and_doc() {
    let session = session().await;
    let mut args = create_args("alpha");
    args["project_path"] = json!(session.project_root.to_string_lossy());
    let receipt = call_tool(&session, "create_spec", args)
        .await
        .expect("create_spec 应成功");
    assert!(receipt.contains("当前阶段：草稿"), "缺当前阶段：{receipt}");
    assert!(receipt.contains("下一步可做："), "缺下一步指引：{receipt}");
    // 落库状态经公开接口核对（list_specs）。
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
    let session = session().await;
    let err = call_tool(&session, "create_spec", json!({ "title": "缺 slug" }))
        .await
        .expect_err("缺必填应拒绝");
    assert_eq!(err.code, "ERR_TOOL_ARGS_INVALID", "{err:?}");
}

#[tokio::test]
async fn create_spec_rejects_escape_doc_paths_with_structured_error() {
    let session = session().await;
    for bad in ["..\\escape.md", "../escape.md", "C:/x/y.md"] {
        let mut args = create_args("escape");
        args["doc_path"] = json!(bad);
        args["project_path"] = json!(session.project_root.to_string_lossy());
        let err = call_tool(&session, "create_spec", args)
            .await
            .expect_err("越界 doc_path 应拒绝");
        assert_eq!(err.code, "ERR_SPEC_DOC_PATH_INVALID", "path={bad} {err:?}");
    }
    // 零落库、零写盘：escape 规格不可列出，越界文件不存在。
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
    // 台账 actor 经公开接口核对（query_spec include=transitions 回执带台账尾帧）。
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

/// 铺到指定状态的规格（全部经 MCP 机械边，生产写径可达）。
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
    // 待验收 → 已完成：人专边拒绝。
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
    // 待验收 → 已废弃：人专边拒绝。
    let err = call_tool(
        &session,
        "transition_spec",
        transition_args(&session, "human", "discarded"),
    )
    .await
    .expect_err("任意非终态→已废弃应拒绝");
    assert_eq!(err.code, "ERR_SPEC_HUMAN_ONLY_EDGE", "{err:?}");
    // 已废弃恢复：经 UI 通道（生产写径）铺出已废弃态后，恢复边仍拒绝。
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
    // 拒绝零落库：公开接口核对终态仍为已废弃，恢复未发生。
    let receipt = query_status(&session, "human").await;
    assert!(
        receipt.contains("（已废弃）"),
        "拒绝后状态不得漂移：{receipt}"
    );
}

#[tokio::test]
async fn note_required_edges_reject_without_note_and_pass_with_note() {
    // 待评审 → 草稿：缺理由拒，附理由放行。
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

    // 待验收 → 进行中：缺理由拒，附理由放行。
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
    let session = session().await;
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
    // 回执「当前阶段」取服务层返回的终态快照（连跳在服务层内部完成后才返回；
    // 批准连跳本身的同事务两跳由 forge-spec 的 specs_transition 契约测试钉住）。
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
    // 预建库（同 session() 装配口径：命中三级候选）。
    forge_spec::service::SpecService::open(&forge_home, &support::TestClock).expect("预建库失败");
    let service =
        forge_spec::service::SpecService::open(&forge_home, &support::TestClock).expect("开库失败");
    let db = forge_mcp::db::BlockingDb::new(service);
    // 持锁线程 panic：闭包 panic 时锁随 unwind 中毒。
    let err = db
        .call::<(), ForgeMcpError>(|_| panic!("持锁线程 panic"))
        .await
        .expect_err("panic 应经 blocking 层上抛");
    assert_eq!(err.code, "ERR_MCP_BLOCKING_CALL", "{err:?}");
    // 中毒后的下一次调用：映射为结构化错误，不再恢复执行。
    let err = db
        .call(|_service| Ok::<(), ForgeMcpError>(()))
        .await
        .expect_err("锁中毒应报错而非恢复执行");
    assert_eq!(err.code, "ERR_MCP_LOCK_POISONED", "{err:?}");
}

// ── 路线图与里程碑：契约与策略门 ──

fn project_arg(session: &support::TestSession) -> Value {
    json!(session.project_root.to_string_lossy())
}

/// 建 roadmap 并铺出里程碑；返回（session, roadmap slug, 首个 milestone id）。
///
/// 生产写径：create_roadmap → create_milestone（首个里程碑创建即开工并带动 roadmap 开工）。
async fn seed_roadmap_with_milestone(roadmap_slug: &str) -> (support::TestSession, String, String) {
    let session = session().await;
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

/// 把里程碑经 MCP 机械边铺到待验收（首个里程碑创建即开工 → 送验收）。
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
    // 完成需用户决定；退回（to=in_progress）可经工具执行但必须附理由。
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
    // 指引与策略门一致：退回（to=in_progress）附理由确实可经工具放行。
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
    // 完成需用户决定；退回（to=in_progress）可经工具执行但必须附理由。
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
    // 指引与策略门一致：退回（to=in_progress）附理由确实可经工具放行。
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
    // 完成需用户决定；退回（to=in_progress）可经工具执行但必须附理由。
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
    let session = session().await;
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
    // 里程碑：待验收 → 已完成 为人专边。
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

    // 路线图：送验收（机械边放行）→ 已完成 为人专边。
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

    // 拒绝零落库：公开接口核对现值未漂移。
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
    // 里程碑：待验收 → 进行中 缺理由拒、附理由放行。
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

    // 路线图：送验收 → 退回进行中，同样缺理由拒、附理由放行。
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
    // 双锚拒绝（入参结构错误）。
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
    // 二移到首位：全量新序回执。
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

// ── restore_context：上下文回执各块 ──

type ToolErr = support::ToolError;

/// 调 restore_context 并把回执解析为 JSON。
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
    // spec 摘要块。
    assert_eq!(value["spec"]["slug"], "ctx");
    assert_eq!(value["spec"]["specStatus"], "awaiting_approval");
    assert_eq!(value["spec"]["title"], "规格 ctx");
    // doc 块：登记路径 + 正文全文。
    assert_eq!(value["doc"]["relPath"], ".forge/specs/ctx/spec.md");
    let content = value["doc"]["content"]
        .as_str()
        .expect("doc.content 应为字符串");
    assert!(content.contains("restore-doc-marker"), "{content}");
    // goals 块：目标判据（判据状态随 Goal 投影）。
    assert_eq!(value["goals"][0]["goalSeq"], 1);
    assert_eq!(value["goals"][0]["title"], "目标一");
    assert_eq!(value["goals"][0]["acs"][0]["criterion"], "目标一完成");
    assert_eq!(value["goals"][0]["acs"][0]["state"], "pending");
    // transitions 块：最近流转（含 actor）。
    let transitions = value["transitions"]
        .as_array()
        .expect("transitions 应为数组");
    assert_eq!(transitions.len(), 1);
    assert_eq!(transitions[0]["from"], "draft");
    assert_eq!(transitions[0]["to"], "awaiting_approval");
    assert_eq!(transitions[0]["actor"], "plugin-tool");
    // roadmap 块：挂链里程碑位置。
    assert_eq!(value["roadmap"]["roadmapSlug"], "ctx-rm");
    assert_eq!(value["roadmap"]["roadmapStatus"], "in_progress");
    assert_eq!(value["roadmap"]["milestoneId"], milestone_id);
    assert_eq!(value["roadmap"]["milestoneSeq"], 1);
    assert_eq!(value["roadmap"]["milestoneTitle"], "里程碑一");
    assert_eq!(value["roadmap"]["seqInRoadmap"], 1);
    assert_eq!(value["roadmap"]["milestoneCount"], 1);
    // next：按当前阶段给出指引（待评审 → 送批准文案）。
    assert_eq!(
        value["next"],
        "评审通过后批准：transition_spec to=approved（Goals 全 completed 时自动连跳待验收）"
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

// ── 目录双工具：forge_dirs / forge_resolve_path ──

/// 调目录工具并把回执解析为 JSON。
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

/// 路径断言：解析值经真实路径规范化（Windows 下带 `\\?\` 前缀），
/// 双侧统一去前缀、归一分隔符后按字符串比对。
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
async fn forge_dirs_lists_all_nine_keys_with_resolved_paths() {
    let session = session().await;
    let value = call_dir(
        &session,
        "forge_dirs",
        json!({ "project_path": project_arg(&session) }),
    )
    .await
    .expect("forge_dirs 应成功");
    assert_eq!(value["ok"], true);
    let paths = value["paths"].as_array().expect("paths 应为数组");
    assert_eq!(paths.len(), 9, "注册表恰九键：{value}");
    // forge 根由 forge.home 一行给出。
    assert_dir(&dir_row(&value, "forge.home")["dir"], &session.forge_home);
    // 无参键带解析出的绝对路径（workspaceRoot = project_path 规范化）。
    assert_dir(
        &dir_row(&value, "project.probes_dir")["dir"],
        &session.project_root.join(".forge/probes"),
    );
    assert_dir(
        &dir_row(&value, "project.tmp_dir")["dir"],
        &session.project_root.join(".forge/tmp"),
    );
    // 带参键 dir 为 null 并列出所需参数。
    let spec_dir = dir_row(&value, "spec.dir");
    assert_eq!(spec_dir["dir"], Value::Null);
    assert_eq!(spec_dir["params"], json!(["slug"]));
    let dossier = dir_row(&value, "spec.dossier_dir");
    assert_eq!(dossier["dir"], Value::Null);
    assert_eq!(dossier["params"], json!(["slug", "localId"]));
}

#[tokio::test]
async fn forge_dirs_without_project_path_uses_server_process_cwd() {
    let session = session().await;
    // 探针替身的 cwd = 临时项目根：不带 project_path 时应按它解析。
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
    let session = session().await;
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
    let session = session().await;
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
async fn forge_resolve_path_rejects_unknown_dest_missing_params_and_bad_params() {
    let session = session().await;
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
        json!({ "dest": "spec.dir", "slug": "../escape", "project_path": project_arg(&session) }),
    )
    .await
    .expect_err("含 .. 的参数应拒绝");
    assert_eq!(err.code, "ERR_DIR_PATH_INVALID", "{err:?}");
}
