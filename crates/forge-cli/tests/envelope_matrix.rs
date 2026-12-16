//! 信封矩阵（格式 × 入口 × 输出形状）：`render(...).map(|v| v.to_string())` 对基线逐字符相等。
//! 基线字符串由改动前实现的 render 一次性产出并硬编码（评审留痕），Deny 与 Diagnostics 形状、
//! 以及 Pass/Diagnostics 的 None 格均在矩阵内；任一格模板键、必填字段或 None 判定漂移即红。
#[expect(dead_code, reason = "集成测试仅按需使用 Agent 枚举")]
#[path = "../src/install/args.rs"]
mod install_args;

mod install {
    pub(crate) use super::install_args as args;
}
#[expect(dead_code, reason = "集成测试直接挂载 hook 模块驱动信封渲染")]
#[path = "../src/hook/mod.rs"]
mod hook;

use forge_agents::Agent;

use hook::normalize::EntryKind;
use hook::render::{HookOutcome, render};

const DENY_REASON: &str = "拒绝原因";
const INJECT_TEXT: &str = "纪律正文";
const STOP_REASON: &str = "回执文本";
const DIAGNOSTICS: [&str; 2] = ["诊断一", "诊断二"];

#[cfg(test)]
fn rewrite() -> HookOutcome {
    HookOutcome::RewriteInput(serde_json::json!({
        "slug": "demo",
        "session_id": "claude-code:s1"
    }))
}

#[cfg(test)]
fn deny() -> HookOutcome {
    HookOutcome::Deny(DENY_REASON.to_owned())
}

#[cfg(test)]
fn inject() -> HookOutcome {
    HookOutcome::Inject(INJECT_TEXT.to_owned())
}

#[cfg(test)]
fn stop_reason() -> HookOutcome {
    HookOutcome::StopReason(STOP_REASON.to_owned())
}

#[cfg(test)]
fn pass() -> HookOutcome {
    HookOutcome::Pass
}

#[cfg(test)]
fn diagnostics() -> HookOutcome {
    HookOutcome::Diagnostics(DIAGNOSTICS.iter().map(|s| (*s).to_owned()).collect())
}

type Row = (
    Agent,
    EntryKind,
    &'static str,
    fn() -> HookOutcome,
    Option<&'static str>,
);

/// HookSpecific 格（claude、codex 共用同一张表，各跑一遍）。
#[cfg(test)]
fn hookspec_rows(agent: Agent) -> Vec<Row> {
    vec![
        (
            agent,
            EntryKind::PreToolUse,
            "RewriteInput",
            rewrite,
            Some(
                "{\"hookSpecificOutput\":{\"hookEventName\":\"PreToolUse\",\"permissionDecision\":\"allow\",\"updatedInput\":{\"session_id\":\"claude-code:s1\",\"slug\":\"demo\"}}}",
            ),
        ),
        (
            agent,
            EntryKind::PreToolUse,
            "Deny",
            deny,
            Some(
                "{\"hookSpecificOutput\":{\"hookEventName\":\"PreToolUse\",\"permissionDecision\":\"deny\",\"permissionDecisionReason\":\"拒绝原因\"}}",
            ),
        ),
        (agent, EntryKind::PreToolUse, "Inject", inject, None),
        (
            agent,
            EntryKind::PreToolUse,
            "StopReason",
            stop_reason,
            None,
        ),
        (agent, EntryKind::PreToolUse, "Pass", pass, None),
        (
            agent,
            EntryKind::PreToolUse,
            "Diagnostics",
            diagnostics,
            None,
        ),
        (agent, EntryKind::WorkerStart, "RewriteInput", rewrite, None),
        (agent, EntryKind::WorkerStart, "Deny", deny, None),
        (
            agent,
            EntryKind::WorkerStart,
            "Inject",
            inject,
            Some(
                "{\"hookSpecificOutput\":{\"additionalContext\":\"纪律正文\",\"hookEventName\":\"SubagentStart\"}}",
            ),
        ),
        (
            agent,
            EntryKind::WorkerStart,
            "StopReason",
            stop_reason,
            None,
        ),
        (agent, EntryKind::WorkerStart, "Pass", pass, None),
        (
            agent,
            EntryKind::WorkerStart,
            "Diagnostics",
            diagnostics,
            None,
        ),
        (agent, EntryKind::WorkerStop, "RewriteInput", rewrite, None),
        (agent, EntryKind::WorkerStop, "Deny", deny, None),
        (agent, EntryKind::WorkerStop, "Inject", inject, None),
        (
            agent,
            EntryKind::WorkerStop,
            "StopReason",
            stop_reason,
            Some("{\"decision\":\"block\",\"reason\":\"回执文本\"}"),
        ),
        (agent, EntryKind::WorkerStop, "Pass", pass, None),
        (
            agent,
            EntryKind::WorkerStop,
            "Diagnostics",
            diagnostics,
            None,
        ),
        (agent, EntryKind::Stop, "RewriteInput", rewrite, None),
        (agent, EntryKind::Stop, "Deny", deny, None),
        (agent, EntryKind::Stop, "Inject", inject, None),
        (
            agent,
            EntryKind::Stop,
            "StopReason",
            stop_reason,
            Some("{\"decision\":\"block\",\"reason\":\"回执文本\"}"),
        ),
        (agent, EntryKind::Stop, "Pass", pass, None),
        (agent, EntryKind::Stop, "Diagnostics", diagnostics, None),
    ]
}

/// Decision 格（Antigravity）：PreToolUse 与 WorkerStart。
#[cfg(test)]
fn decision_pre_and_start_rows() -> Vec<Row> {
    let agent = Agent::Antigravity;
    vec![
        (
            agent,
            EntryKind::PreToolUse,
            "RewriteInput",
            rewrite,
            Some(
                "{\"decision\":\"allow\",\"overwrite\":{\"session_id\":\"claude-code:s1\",\"slug\":\"demo\"}}",
            ),
        ),
        (
            agent,
            EntryKind::PreToolUse,
            "Deny",
            deny,
            Some("{\"decision\":\"deny\",\"reason\":\"拒绝原因\"}"),
        ),
        (agent, EntryKind::PreToolUse, "Inject", inject, None),
        (
            agent,
            EntryKind::PreToolUse,
            "StopReason",
            stop_reason,
            None,
        ),
        (
            agent,
            EntryKind::PreToolUse,
            "Pass",
            pass,
            Some("{\"decision\":\"allow\"}"),
        ),
        (
            agent,
            EntryKind::PreToolUse,
            "Diagnostics",
            diagnostics,
            None,
        ),
        (agent, EntryKind::WorkerStart, "RewriteInput", rewrite, None),
        (agent, EntryKind::WorkerStart, "Deny", deny, None),
        (
            agent,
            EntryKind::WorkerStart,
            "Inject",
            inject,
            Some("{\"injectSteps\":[{\"systemMessage\":{\"systemMessage\":\"纪律正文\"}}]}"),
        ),
        (
            agent,
            EntryKind::WorkerStart,
            "StopReason",
            stop_reason,
            None,
        ),
        (agent, EntryKind::WorkerStart, "Pass", pass, None),
        (
            agent,
            EntryKind::WorkerStart,
            "Diagnostics",
            diagnostics,
            None,
        ),
    ]
}

/// Decision 格（Antigravity）：WorkerStop 与 Stop。
#[cfg(test)]
fn decision_stop_rows() -> Vec<Row> {
    let agent = Agent::Antigravity;
    vec![
        (agent, EntryKind::WorkerStop, "RewriteInput", rewrite, None),
        (agent, EntryKind::WorkerStop, "Deny", deny, None),
        (agent, EntryKind::WorkerStop, "Inject", inject, None),
        (
            agent,
            EntryKind::WorkerStop,
            "StopReason",
            stop_reason,
            Some("{\"decision\":\"continue\",\"reason\":\"回执文本\"}"),
        ),
        (
            agent,
            EntryKind::WorkerStop,
            "Pass",
            pass,
            Some("{\"decision\":\"stop\"}"),
        ),
        (
            agent,
            EntryKind::WorkerStop,
            "Diagnostics",
            diagnostics,
            None,
        ),
        (agent, EntryKind::Stop, "RewriteInput", rewrite, None),
        (agent, EntryKind::Stop, "Deny", deny, None),
        (agent, EntryKind::Stop, "Inject", inject, None),
        (
            agent,
            EntryKind::Stop,
            "StopReason",
            stop_reason,
            Some("{\"decision\":\"continue\",\"reason\":\"回执文本\"}"),
        ),
        (
            agent,
            EntryKind::Stop,
            "Pass",
            pass,
            Some("{\"decision\":\"stop\"}"),
        ),
        (agent, EntryKind::Stop, "Diagnostics", diagnostics, None),
    ]
}

#[cfg(test)]
fn matrix() -> Vec<Row> {
    let mut rows = hookspec_rows(Agent::ClaudeCode);
    rows.extend(hookspec_rows(Agent::Codex));
    rows.extend(decision_pre_and_start_rows());
    rows.extend(decision_stop_rows());
    rows
}

#[test]
fn envelope_matches_pre_change_baseline_cell_by_cell() {
    for (index, (agent, entry, shape, outcome, expected)) in matrix().into_iter().enumerate() {
        let actual = render(agent, entry, &outcome()).map(|v| v.to_string());
        assert_eq!(
            actual.as_deref(),
            expected,
            "信封矩阵第 {index} 格漂移：{agent:?} × {entry:?} × {shape}"
        );
    }
}

#[test]
fn matrix_enumerates_all_format_entry_shape_cells() {
    use std::collections::BTreeSet;

    let rows = matrix();
    assert_eq!(
        rows.len(),
        72,
        "矩阵应含 claude/codex/agy × 4 入口 × 6 形状全格"
    );
    for agent in [Agent::ClaudeCode, Agent::Codex, Agent::Antigravity] {
        let own: Vec<&Row> = rows.iter().filter(|(a, ..)| *a == agent).collect();
        let shapes: BTreeSet<&str> = own.iter().map(|(_, _, shape, _, _)| *shape).collect();
        assert_eq!(shapes.len(), 6, "形状缺格：{agent:?}");
        for required in ["Deny", "Diagnostics"] {
            assert!(shapes.contains(required), "缺 {required} 形状：{agent:?}");
        }
        let mut cells: Vec<(EntryKind, &str)> = Vec::new();
        for (_, entry, shape, _, _) in &own {
            let cell = (*entry, *shape);
            if !cells.contains(&cell) {
                cells.push(cell);
            }
        }
        assert_eq!(cells.len(), 24, "（入口 × 形状）组合缺格：{agent:?}");
    }
}
