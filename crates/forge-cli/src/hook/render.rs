//! `hook stop` 拦停正文的单源入口：与 MCP `claim_task` 用同一份回执渲染。
//! 信封 JSON 本体由 forge-agents 的 `envelope::render` 按 `hook.envelope` 臂产出。

use forge_dispatch::claim::ClaimReceipt;
use forge_mcp::render::{ExpertProbe, ProbeContext, render_claim_receipt};

use forge_agents::envelope::HookOutcome;

#[must_use]
pub(crate) fn stop_reason(
    receipt: &ClaimReceipt,
    experts: &dyn ExpertProbe,
    ctx: &ProbeContext<'_>,
) -> HookOutcome {
    HookOutcome::StopReason(render_claim_receipt(receipt, experts, ctx))
}

#[cfg(test)]
mod tests {
    use forge_dispatch::claim::{ClaimReceipt, ClaimedReceipt};
    use forge_mcp::render::{ExpertProbe, ProbeContext, render_claim_receipt};

    use super::{HookOutcome, stop_reason};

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
    fn stop_reason_delegates_to_the_single_source_claim_receipt_renderer() {
        let receipt = claimed();
        let ctx = ProbeContext {
            session_id: "claude-code:s1",
            project_root: None,
        };
        let HookOutcome::StopReason(text) = stop_reason(&receipt, &FixedProbe, &ctx) else {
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
    }
}
