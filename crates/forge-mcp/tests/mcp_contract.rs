//! forge-mcp 契约测试：经 rmcp 进程内传输驱动真实服务。
//!
//! 覆盖：tools/list 清单与 schema、写工具回执尾两行、结构化错误码、
//! 人专边与须附理由边的策略门、台账 actor、公开接口核对落库状态。

#![cfg(test)]

#[cfg(test)]
mod support;

use serde_json::{Value, json};

use support::{call_tool, project_key_of, session, ui_transition};

/// dsh 内置工具名全集：规格六 + 路线图五 + 里程碑六 + restore_context（顺序 = 注册序）。
const EXPECTED_TOOL_NAMES: [&str; 18] = [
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
