//! 按宿主渲染：同一份内核输出（spec 2.5 的四形状）在各宿主上的 JSON 信封（api-usage 9.5）。
//! 必填项（`permissionDecision`、Antigravity 的 `decision`）与放行形状由本层单点补齐。
//! `stop` 拦停正文的单一事实源是 forge-mcp 的 `render_claim_receipt`。

use serde_json::{Value, json};

use forge_dispatch::claim::ClaimReceipt;
use forge_mcp::render::{ExpertProbe, ProbeContext, render_claim_receipt};

use forge_agents::Agent;

use super::normalize::EntryKind;

#[derive(Debug, Clone, PartialEq)]
pub(crate) enum HookOutcome {
    Inject(String),
    /// 只写标准错误诊断、不改写输出（多条在途尝试不猜测归属等）。
    Diagnostics(Vec<String>),
    /// 带前缀派发但对账或类型核验失败：拒绝本次调用并把原因给模型。
    Deny(String),
    RewriteInput(Value),
    StopReason(String),
    Pass,
}

/// `hook stop` 拦停正文的单源入口：与 MCP `claim_task` 用同一份回执渲染。
#[must_use]
pub(crate) fn stop_reason(
    receipt: &ClaimReceipt,
    experts: &dyn ExpertProbe,
    ctx: &ProbeContext<'_>,
) -> HookOutcome {
    HookOutcome::StopReason(render_claim_receipt(receipt, experts, ctx))
}

/// 渲染为宿主信封；`None` 表示该宿主放行时不写任何输出（Claude Code 的空输出）。
#[must_use]
pub(crate) fn render(agent: Agent, entry: EntryKind, outcome: &HookOutcome) -> Option<Value> {
    match agent {
        Agent::ClaudeCode | Agent::Codex => claude(entry, outcome),
        Agent::Antigravity => antigravity(entry, outcome),
    }
}

fn claude(entry: EntryKind, outcome: &HookOutcome) -> Option<Value> {
    match (entry, outcome) {
        (EntryKind::PreToolUse, HookOutcome::RewriteInput(updated_input)) => Some(json!({
            "hookSpecificOutput": {
                "hookEventName": "PreToolUse",
                "permissionDecision": "allow",
                "updatedInput": updated_input,
            }
        })),
        (EntryKind::PreToolUse, HookOutcome::Deny(reason)) => Some(json!({
            "hookSpecificOutput": {
                "hookEventName": "PreToolUse",
                "permissionDecision": "deny",
                "permissionDecisionReason": reason,
            }
        })),
        (EntryKind::WorkerStart, HookOutcome::Inject(text)) => Some(json!({
            "hookSpecificOutput": {
                "hookEventName": "SubagentStart",
                "additionalContext": text,
            }
        })),
        (EntryKind::WorkerStop | EntryKind::Stop, HookOutcome::StopReason(reason)) => {
            Some(json!({ "decision": "block", "reason": reason }))
        }
        (_, _) => None,
    }
}

fn antigravity(entry: EntryKind, outcome: &HookOutcome) -> Option<Value> {
    match (entry, outcome) {
        (EntryKind::PreToolUse, HookOutcome::RewriteInput(overwrite)) => {
            Some(json!({ "decision": "allow", "overwrite": overwrite }))
        }
        (EntryKind::PreToolUse, HookOutcome::Pass) => Some(json!({ "decision": "allow" })),
        (EntryKind::PreToolUse, HookOutcome::Deny(reason)) => {
            Some(json!({ "decision": "deny", "reason": reason }))
        }
        (EntryKind::WorkerStart, HookOutcome::Inject(text)) => Some(json!({
            "injectSteps": [ { "systemMessage": { "systemMessage": text } } ]
        })),
        (EntryKind::WorkerStop | EntryKind::Stop, HookOutcome::StopReason(reason)) => {
            Some(json!({ "decision": "continue", "reason": reason }))
        }
        (EntryKind::WorkerStop | EntryKind::Stop, HookOutcome::Pass) => {
            Some(json!({ "decision": AGY_STOP_PASS }))
        }
        (_, _) => None,
    }
}

/// Antigravity `Stop` 放行的必填 `decision` 取值（渲染层单点常量，3.6 第 5 项核实口径）。
const AGY_STOP_PASS: &str = "stop";

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::{Agent, EntryKind, HookOutcome, render};
    use crate::hook::agent::session_prefix;
    use forge_dispatch::claim::{ClaimReceipt, ClaimedReceipt};
    use forge_mcp::render::{ExpertProbe, ProbeContext, render_claim_receipt};

    struct FixedProbe;

    impl ExpertProbe for FixedProbe {
        fn is_installed(&self, _expert: &str, _ctx: &ProbeContext<'_>) -> bool {
            true
        }
    }

    fn claimed() -> ClaimReceipt {
        ClaimReceipt::Claimed(ClaimedReceipt {
            task_id: "tid".to_owned(),
            slug: "demo".to_owned(),
            local_id: "1.2".to_owned(),
            attempt_id: "aid".to_owned(),
            attempt_seq: 1,
            resumed: false,
            title: "标题".to_owned(),
            expert: Some("feature-builder".to_owned()),
            diagnostics: Vec::new(),
        })
    }

    #[test]
    fn claude_pre_tool_use_rewrite_wraps_updated_input_with_allow() {
        let outcome = HookOutcome::RewriteInput(json!({ "slug": "demo" }));
        let value =
            render(Agent::ClaudeCode, EntryKind::PreToolUse, &outcome).expect("改写应产出 JSON");
        assert_eq!(value["hookSpecificOutput"]["hookEventName"], "PreToolUse");
        assert_eq!(value["hookSpecificOutput"]["permissionDecision"], "allow");
        assert_eq!(value["hookSpecificOutput"]["updatedInput"]["slug"], "demo");
    }

    #[test]
    fn claude_worker_start_wraps_additional_context() {
        let outcome = HookOutcome::Inject("纪律正文".to_owned());
        let value =
            render(Agent::ClaudeCode, EntryKind::WorkerStart, &outcome).expect("注入应产出 JSON");
        assert_eq!(
            value["hookSpecificOutput"]["hookEventName"],
            "SubagentStart"
        );
        assert_eq!(value["hookSpecificOutput"]["additionalContext"], "纪律正文");
    }

    #[test]
    fn claude_block_reason_and_empty_pass() {
        let value = render(
            Agent::ClaudeCode,
            EntryKind::WorkerStop,
            &HookOutcome::StopReason("结算提示".to_owned()),
        )
        .expect("拦停应产出 JSON");
        assert_eq!(value, json!({ "decision": "block", "reason": "结算提示" }));
        let value = render(
            Agent::ClaudeCode,
            EntryKind::Stop,
            &HookOutcome::StopReason("回执".to_owned()),
        )
        .expect("拦停应产出 JSON");
        assert_eq!(value, json!({ "decision": "block", "reason": "回执" }));
        for entry in [
            EntryKind::PreToolUse,
            EntryKind::WorkerStart,
            EntryKind::WorkerStop,
            EntryKind::Stop,
        ] {
            assert!(
                render(Agent::ClaudeCode, entry, &HookOutcome::Pass).is_none(),
                "Claude 放行输出应为空：{entry:?}"
            );
        }
    }

    #[test]
    fn antigravity_rewrite_inject_and_stop_matrix() {
        let value = render(
            Agent::Antigravity,
            EntryKind::PreToolUse,
            &HookOutcome::RewriteInput(json!({ "session_id": "agy:c1" })),
        )
        .expect("改写应产出 JSON");
        assert_eq!(
            value,
            json!({ "decision": "allow", "overwrite": { "session_id": "agy:c1" } })
        );
        let value = render(
            Agent::Antigravity,
            EntryKind::PreToolUse,
            &HookOutcome::Pass,
        )
        .expect("Agy PreToolUse 放行应显式 allow");
        assert_eq!(value, json!({ "decision": "allow" }));
        let value = render(
            Agent::Antigravity,
            EntryKind::WorkerStart,
            &HookOutcome::Inject("纪律正文".to_owned()),
        )
        .expect("注入应产出 JSON");
        assert_eq!(
            value,
            json!({ "injectSteps": [ { "systemMessage": { "systemMessage": "纪律正文" } } ] })
        );
        let value = render(
            Agent::Antigravity,
            EntryKind::Stop,
            &HookOutcome::StopReason("回执".to_owned()),
        )
        .expect("拦停应产出 JSON");
        assert_eq!(value, json!({ "decision": "continue", "reason": "回执" }));
        let value = render(Agent::Antigravity, EntryKind::Stop, &HookOutcome::Pass)
            .expect("Agy Stop 放行必填 decision");
        assert_eq!(value, json!({ "decision": "stop" }));
    }

    #[test]
    fn stop_reason_delegates_to_the_single_source_claim_receipt_renderer() {
        let receipt = claimed();
        let ctx = ProbeContext {
            session_id: "claude-code:s1",
            project_root: None,
        };
        let HookOutcome::StopReason(text) = super::stop_reason(&receipt, &FixedProbe, &ctx) else {
            panic!("应为 StopReason");
        };
        assert_eq!(
            text,
            render_claim_receipt(&receipt, &FixedProbe, &ctx),
            "stop 拦停正文必须与 claim_task 回执渲染逐字一致"
        );
        assert!(text.contains("Agent(type=\"feature-builder\""));
        assert!(text.contains("demo/1.2"));
        assert!(!text.contains("## 任务目标"), "回执不含简报正文");
        assert_eq!(session_prefix(Agent::ClaudeCode), "claude-code:");
    }

    #[test]
    fn codex_reuses_claude_envelope_and_renders_none_on_pass() {
        let pre_tool = render(
            Agent::Codex,
            EntryKind::PreToolUse,
            &HookOutcome::RewriteInput(json!({
                "slug": "codex-dispatch",
                "session_id": "codex:sess-01",
                "cwd": "/repo/forge-studio"
            })),
        )
        .expect("Codex PreToolUse 改写应产出 JSON");
        assert_eq!(
            pre_tool,
            json!({
                "hookSpecificOutput": {
                    "hookEventName": "PreToolUse",
                    "permissionDecision": "allow",
                    "updatedInput": {
                        "slug": "codex-dispatch",
                        "session_id": "codex:sess-01",
                        "cwd": "/repo/forge-studio"
                    }
                }
            })
        );

        let worker_start = render(
            Agent::Codex,
            EntryKind::WorkerStart,
            &HookOutcome::Inject("纪律正文".to_owned()),
        )
        .expect("Codex WorkerStart 注入应产出 JSON");
        assert_eq!(
            worker_start,
            json!({
                "hookSpecificOutput": {
                    "hookEventName": "SubagentStart",
                    "additionalContext": "纪律正文"
                }
            })
        );

        let worker_stop = render(
            Agent::Codex,
            EntryKind::WorkerStop,
            &HookOutcome::StopReason("结算提示".to_owned()),
        )
        .expect("Codex WorkerStop 拦停应产出 JSON");
        assert_eq!(
            worker_stop,
            json!({ "decision": "block", "reason": "结算提示" })
        );

        let stop = render(
            Agent::Codex,
            EntryKind::Stop,
            &HookOutcome::StopReason("回执".to_owned()),
        )
        .expect("Codex Stop 拦停应产出 JSON");
        assert_eq!(stop, json!({ "decision": "block", "reason": "回执" }));

        for entry in [
            EntryKind::PreToolUse,
            EntryKind::WorkerStart,
            EntryKind::WorkerStop,
            EntryKind::Stop,
        ] {
            for outcome in [
                HookOutcome::Pass,
                HookOutcome::Diagnostics(vec!["diag".to_owned()]),
            ] {
                assert!(
                    render(Agent::Codex, entry, &outcome).is_none(),
                    "Codex 放行或仅诊断输出应为空：{entry:?} / {outcome:?}"
                );
            }
        }
    }
}
