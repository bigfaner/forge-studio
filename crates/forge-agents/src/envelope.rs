//! 按信封格式渲染：同一份内核输出（spec 2.5 的四形状）在各信封臂上的 JSON 信封（api-usage 9.5）。
//! 必填项（`permissionDecision`、Decision 臂的 `decision`）与放行形状由本层单点补齐。

use serde_json::{Value, json};

use crate::definition::AgentDefinition;
use crate::format::{DecisionTemplate, EnvelopeFill, HookEnvelope};
use crate::normalize::EntryKind;

#[derive(Debug, Clone, PartialEq)]
pub enum HookOutcome {
    Inject(String),
    /// 只写标准错误诊断、不改写输出（多条在途尝试不猜测归属等）。
    Diagnostics(Vec<String>),
    /// 带前缀派发但对账或类型核验失败：拒绝本次调用并把原因给模型。
    Deny(String),
    RewriteInput(Value),
    StopReason(String),
    Pass,
}

/// 渲染为信封 JSON；`None` 表示该格式放行时不写任何输出（HookSpecific 臂的空输出）。
#[must_use]
pub fn render(
    definition: &AgentDefinition,
    entry: EntryKind,
    outcome: &HookOutcome,
) -> Option<Value> {
    match &definition.hook.envelope {
        HookEnvelope::HookSpecific(fill) => hook_specific(entry, outcome, fill),
        HookEnvelope::Decision(template) => decision(entry, outcome, template),
    }
}

fn hook_specific(entry: EntryKind, outcome: &HookOutcome, fill: &EnvelopeFill) -> Option<Value> {
    match (entry, outcome) {
        (EntryKind::PreToolUse, HookOutcome::RewriteInput(updated_input)) => Some(json!({
            "hookSpecificOutput": {
                "hookEventName": fill.pre_tool_use_event,
                "permissionDecision": "allow",
                "updatedInput": updated_input,
            }
        })),
        (EntryKind::PreToolUse, HookOutcome::Deny(reason)) => Some(json!({
            "hookSpecificOutput": {
                "hookEventName": fill.pre_tool_use_event,
                "permissionDecision": "deny",
                "permissionDecisionReason": reason,
            }
        })),
        (EntryKind::WorkerStart, HookOutcome::Inject(text)) => Some(json!({
            "hookSpecificOutput": {
                "hookEventName": fill.worker_start_event,
                "additionalContext": text,
            }
        })),
        (EntryKind::WorkerStop | EntryKind::Stop, HookOutcome::StopReason(reason)) => {
            Some(json!({ "decision": "block", "reason": reason }))
        }
        (_, _) => None,
    }
}

fn decision(entry: EntryKind, outcome: &HookOutcome, template: &DecisionTemplate) -> Option<Value> {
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
            Some(json!({ "decision": template.stop_pass }))
        }
        (_, _) => None,
    }
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::{HookOutcome, render};
    use crate::definition::Agent;
    use crate::normalize::EntryKind;

    #[test]
    fn claude_pre_tool_use_rewrite_wraps_updated_input_with_allow() {
        let outcome = HookOutcome::RewriteInput(json!({ "slug": "demo" }));
        let value = render(
            Agent::ClaudeCode.definition(),
            EntryKind::PreToolUse,
            &outcome,
        )
        .expect("改写应产出 JSON");
        assert_eq!(value["hookSpecificOutput"]["hookEventName"], "PreToolUse");
        assert_eq!(value["hookSpecificOutput"]["permissionDecision"], "allow");
        assert_eq!(value["hookSpecificOutput"]["updatedInput"]["slug"], "demo");
    }

    #[test]
    fn claude_worker_start_wraps_additional_context() {
        let outcome = HookOutcome::Inject("纪律正文".to_owned());
        let value = render(
            Agent::ClaudeCode.definition(),
            EntryKind::WorkerStart,
            &outcome,
        )
        .expect("注入应产出 JSON");
        assert_eq!(
            value["hookSpecificOutput"]["hookEventName"],
            "SubagentStart"
        );
        assert_eq!(value["hookSpecificOutput"]["additionalContext"], "纪律正文");
    }

    #[test]
    fn claude_block_reason_and_empty_pass() {
        let value = render(
            Agent::ClaudeCode.definition(),
            EntryKind::WorkerStop,
            &HookOutcome::StopReason("结算提示".to_owned()),
        )
        .expect("拦停应产出 JSON");
        assert_eq!(value, json!({ "decision": "block", "reason": "结算提示" }));
        let value = render(
            Agent::ClaudeCode.definition(),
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
                render(Agent::ClaudeCode.definition(), entry, &HookOutcome::Pass).is_none(),
                "Claude 放行输出应为空：{entry:?}"
            );
        }
    }

    #[test]
    fn antigravity_rewrite_inject_and_stop_matrix() {
        let value = render(
            Agent::Antigravity.definition(),
            EntryKind::PreToolUse,
            &HookOutcome::RewriteInput(json!({ "session_id": "agy:c1" })),
        )
        .expect("改写应产出 JSON");
        assert_eq!(
            value,
            json!({ "decision": "allow", "overwrite": { "session_id": "agy:c1" } })
        );
        let value = render(
            Agent::Antigravity.definition(),
            EntryKind::PreToolUse,
            &HookOutcome::Pass,
        )
        .expect("Agy PreToolUse 放行应显式 allow");
        assert_eq!(value, json!({ "decision": "allow" }));
        let value = render(
            Agent::Antigravity.definition(),
            EntryKind::WorkerStart,
            &HookOutcome::Inject("纪律正文".to_owned()),
        )
        .expect("注入应产出 JSON");
        assert_eq!(
            value,
            json!({ "injectSteps": [ { "systemMessage": { "systemMessage": "纪律正文" } } ] })
        );
        let value = render(
            Agent::Antigravity.definition(),
            EntryKind::Stop,
            &HookOutcome::StopReason("回执".to_owned()),
        )
        .expect("拦停应产出 JSON");
        assert_eq!(value, json!({ "decision": "continue", "reason": "回执" }));
        let value = render(
            Agent::Antigravity.definition(),
            EntryKind::Stop,
            &HookOutcome::Pass,
        )
        .expect("Agy Stop 放行必填 decision");
        assert_eq!(value, json!({ "decision": "stop" }));
    }

    #[test]
    fn codex_reuses_claude_envelope_and_renders_none_on_pass() {
        let pre_tool = render(
            Agent::Codex.definition(),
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
            Agent::Codex.definition(),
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
            Agent::Codex.definition(),
            EntryKind::WorkerStop,
            &HookOutcome::StopReason("结算提示".to_owned()),
        )
        .expect("Codex WorkerStop 拦停应产出 JSON");
        assert_eq!(
            worker_stop,
            json!({ "decision": "block", "reason": "结算提示" })
        );

        let stop = render(
            Agent::Codex.definition(),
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
                    render(Agent::Codex.definition(), entry, &outcome).is_none(),
                    "Codex 放行或仅诊断输出应为空：{entry:?} / {outcome:?}"
                );
            }
        }
    }
}
