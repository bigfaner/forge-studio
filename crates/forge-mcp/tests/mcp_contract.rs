//! forge-mcp 契约测试：经 rmcp 进程内传输驱动真实服务。
//!
//! 覆盖：tools/list 清单与 schema、写工具回执尾两行、结构化错误码、
//! 人专边与须附理由边的策略门、台账 actor、公开接口核对落库状态。

#![cfg(test)]

#[cfg(test)]
mod support;

use serde_json::{Value, json};

use support::{call_tool, project_key_of, session, ui_transition};

/// dsh 内置规格六工具名（顺序 = 注册序）。
const EXPECTED_TOOL_NAMES: [&str; 6] = [
    "create_spec",
    "update_spec",
    "replace_spec_goals",
    "transition_spec",
    "query_spec",
    "list_specs",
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
async fn tools_list_exposes_exactly_the_six_spec_tools() {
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
    assert_eq!(names, expected, "工具清单与 dsh 内置规格六工具不一致");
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
    let path = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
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
