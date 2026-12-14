#![cfg(test)]

//! `submit_triage` 工具契约（api-usage §2）：会话参数缺席拒收、e2e 处置链
//! （阻塞结算 → 派生卡终止化 → triage_required → escalate → 待裁决回执）。

#[cfg(test)]
mod support;

use serde_json::{Value, json};
use support::{call_tool, session, test_now};

const SESSION: &str = "claude-code:session-triage";

fn merged(mut base: Value, extra: &Value) -> Value {
    let extra = extra.as_object().expect("extra 是 JSON 对象").clone();
    let object = base.as_object_mut().expect("base 是 JSON 对象");
    for (key, value) in extra {
        object.insert(key, value);
    }
    base
}

fn session_args(session: &support::TestSession) -> Value {
    json!({
        "session_id": SESSION,
        "cwd": session.project_root.to_string_lossy(),
        "project_path": session.project_root.to_string_lossy(),
    })
}

async fn claim(session: &support::TestSession) -> String {
    call_tool(
        session,
        "claim_task",
        merged(json!({ "slug": "triage-mcp-spec" }), &session_args(session)),
    )
    .await
    .expect("claim_task 应成功")
}

#[tokio::test]
async fn submit_triage_without_session_context_is_rejected() {
    let session = session();
    let error = call_tool(
        &session,
        "submit_triage",
        json!({
            "slug": "triage-mcp-spec",
            "local_id": "1.1",
            "decision": { "action": "escalate", "escalation_note": "说明" },
            "report": "报告",
        }),
    )
    .await
    .expect_err("会话参数缺席应拒收");
    assert_eq!(error.code, "ERR_SESSION_CONTEXT_MISSING", "{error}");
}

/// 处置候选夹具：建卡 → 领取 → worker 阻塞结算（内核派生修复卡）→ 派生卡被拒绝，
/// 源任务失去活后继成为处置候选。
async fn blocked_candidate_via_tools(session: &support::TestSession, args: &Value) {
    call_tool(
        session,
        "add_tasks",
        json!({
            "slug": "triage-mcp-spec",
            "tasks": [{
                "local_id": "1.1",
                "title": "受阻任务",
                "expert": "rust-dev",
                "tiers": ["internal-api"],
                "acceptance_criteria": ["判据一"],
            }],
            "project_path": session.project_root.to_string_lossy(),
        }),
    )
    .await
    .expect("add_tasks 应成功");
    claim(session).await;
    call_tool(
        session,
        "submit_task",
        merged(
            json!({
                "slug": "triage-mcp-spec",
                "local_id": "1.1",
                "result": "blocked",
                "ac_results": [{ "met": false, "evidence": "受阻：门禁未过" }],
                "blocked": { "reason": "cargo gate 失败", "kind": "new-problem" },
            }),
            args,
        ),
    )
    .await
    .expect("submit_task blocked 应成功");
    call_tool(
        session,
        "transition_task",
        merged(
            json!({
                "slug": "triage-mcp-spec",
                "local_id": "fix-1",
                "to_status": "rejected",
                "reason": "处置切片：派生卡被拒绝",
            }),
            args,
        ),
    )
    .await
    .expect("transition_task 应成功");
}

#[tokio::test]
async fn submit_triage_runs_the_blocked_settlement_to_escalation_chain() {
    let session = session();
    let args = session_args(&session);
    blocked_candidate_via_tools(&session, &args).await;

    let required = claim(&session).await;
    assert!(
        required.contains("⚠ 需要阻塞处置：triage-mcp-spec/1.1"),
        "{required}"
    );
    assert!(
        required.contains("forge-dispatch: kind=triage; slug=triage-mcp-spec; local_id=1.1"),
        "{required}"
    );

    // 动作越出封闭枚举：计次拒绝。
    let invalid = call_tool(
        &session,
        "submit_triage",
        merged(
            json!({
                "slug": "triage-mcp-spec",
                "local_id": "1.1",
                "decision": { "action": "ask-user" },
                "report": "报告",
            }),
            &args,
        ),
    )
    .await
    .expect_err("越权动作应拒收");
    assert_eq!(invalid.code, "ERR_TRIAGE_ACTION_INVALID", "{invalid}");

    // 重新发起处置后提交 escalate：保持受阻态并记待裁决。
    claim(&session).await;
    let applied = call_tool(
        &session,
        "submit_triage",
        merged(
            json!({
                "slug": "triage-mcp-spec",
                "local_id": "1.1",
                "decision": {
                    "action": "escalate",
                    "escalation_note": "受保护文件改动需用户授权",
                },
                "report": "triage-analyst 报告正文",
            }),
            &args,
        ),
    )
    .await
    .expect("submit_triage escalate 应成功");
    assert!(
        applied.contains("⚠ 处置已上报待裁决：triage-mcp-spec/1.1（escalate）"),
        "{applied}"
    );
    assert!(
        applied.contains("- 上报说明：受保护文件改动需用户授权"),
        "{applied}"
    );

    // 升级待裁决后按待裁决处理。
    let awaiting = claim(&session).await;
    assert!(awaiting.contains("⚠ 运行待裁决"), "{awaiting}");
    assert!(
        awaiting.contains("[escalated] triage-mcp-spec/1.1"),
        "{awaiting}"
    );

    // 库内事实：待裁决留痕。
    let conn = forge_task::migrations::open_task_db(
        &session.forge_home.join("db").join("forge").join("forge.db"),
        &test_now().format("%Y-%m-%d").to_string(),
    )
    .expect("开库失败");
    let mut statement = conn
        .prepare("SELECT event_type FROM dispatch_events WHERE stream = 'escalation' ORDER BY seq")
        .expect("prepare");
    let kinds: Vec<String> = statement
        .query_map([], |row| row.get::<_, String>(0))
        .expect("query")
        .collect::<Result<Vec<_>, _>>()
        .expect("rows");
    assert_eq!(kinds, vec!["escalation.opened"], "{kinds:?}");
}
