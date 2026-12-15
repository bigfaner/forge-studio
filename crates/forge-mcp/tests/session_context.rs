#![cfg(test)]

//! 会话身份与项目寻址（api-usage §3）：五个写工具在会话参数缺席时以
//! ERR_SESSION_CONTEXT_MISSING 拒收（回执指明安装 hook）；会话 cwd 作为
//! submit_task 的首个寻址缺省；两个会话的会话参数互不影响。

#[cfg(test)]
mod support;

use serde_json::{Value, json};
use support::{call_tool, session, session_with_expert_probe};

const EXPERT: &str = "feature-builder";

fn project_path(session: &support::TestSession) -> String {
    session.project_root.to_string_lossy().into_owned()
}

fn session_args(session: &support::TestSession, session_id: &str, slug: &str) -> Value {
    json!({
        "slug": slug,
        "session_id": session_id,
        "cwd": project_path(session),
    })
}

async fn seed_task(session: &support::TestSession, slug: &str) {
    call_tool(
        session,
        "add_tasks",
        json!({
            "slug": slug,
            "tasks": [{
                "local_id": "1.1",
                "title": "会话身份夹具任务",
                "expert": EXPERT,
                "tiers": ["internal-api"],
                "acceptance_criteria": ["判据一"],
            }],
            "project_path": project_path(session),
        }),
    )
    .await
    .expect("add_tasks 应成功");
}

#[tokio::test]
async fn submit_task_without_session_context_is_rejected() {
    let session = session();
    let error = call_tool(
        &session,
        "submit_task",
        json!({
            "slug": "session-ctx-spec",
            "local_id": "1.1",
            "result": "success",
        }),
    )
    .await
    .expect_err("会话参数缺席应拒收");
    assert_eq!(error.code, "ERR_SESSION_CONTEXT_MISSING", "{error}");
    assert!(
        error.data["hint"]
            .as_str()
            .expect("hint")
            .contains("forge install"),
        "错误信封携带安装 hook 指引：{error}"
    );
}

#[tokio::test]
async fn review_task_ac_without_session_context_is_rejected() {
    let session = session();
    let error = call_tool(
        &session,
        "review_task_ac",
        json!({
            "slug": "session-ctx-spec",
            "local_id": "1.1",
            "caller": "main-agent",
            "results": [{ "criterion": "判据一", "met": true, "evidence": "凭证" }],
        }),
    )
    .await
    .expect_err("会话参数缺席应拒收");
    assert_eq!(error.code, "ERR_SESSION_CONTEXT_MISSING", "{error}");
}

#[tokio::test]
async fn submit_task_addresses_the_project_by_session_cwd() {
    let session = session();
    seed_task(&session, "session-cwd-spec").await;
    call_tool(
        &session,
        "claim_task",
        json!({
            "slug": "session-cwd-spec",
            "session_id": "claude-code:session-cwd",
            "cwd": project_path(&session),
        }),
    )
    .await
    .expect("claim_task 应成功");
    let receipt = call_tool(
        &session,
        "submit_task",
        json!({
            "slug": "session-cwd-spec",
            "local_id": "1.1",
            "result": "blocked",
            "ac_results": [{ "met": false, "evidence": "受阻：门禁未过" }],
            "blocked": { "reason": "cargo gate 失败", "kind": "new-problem" },
            "session_id": "claude-code:session-cwd",
            "cwd": project_path(&session),
        }),
    )
    .await
    .expect("以会话 cwd 寻址的 submit_task 应成功");
    assert!(
        receipt.starts_with("✓ 结算完成：session-cwd-spec/1.1"),
        "{receipt}"
    );
}

#[tokio::test]
async fn two_sessions_keep_their_session_params_independent() {
    let session = session_with_expert_probe(&[EXPERT]);
    seed_task(&session, "session-iso-spec").await;

    let claimed = call_tool(
        &session,
        "claim_task",
        session_args(&session, "claude-code:session-a", "session-iso-spec"),
    )
    .await
    .expect("会话 A 领取应成功");
    assert!(
        claimed.starts_with("✓ 已领取任务：session-iso-spec/1.1"),
        "{claimed}"
    );

    let busy = call_tool(
        &session,
        "claim_task",
        session_args(&session, "agy:session-b", "session-iso-spec"),
    )
    .await
    .expect("会话 B 领取应得到并发上限回执");
    assert!(busy.starts_with("⏳ 达到并发上限"), "{busy}");

    let detached = call_tool(
        &session,
        "stop_task_loop",
        json!({ "session_id": "claude-code:session-a" }),
    )
    .await
    .expect("会话 A 解绑应成功");
    assert!(detached.contains("已解除调度绑定"), "{detached}");

    let error = call_tool(
        &session,
        "stop_task_loop",
        json!({ "session_id": "agy:session-b" }),
    )
    .await
    .expect_err("会话 B 无绑定应拒绝");
    assert_eq!(error.code, "ERR_NOT_BOUND", "{error}");
}
