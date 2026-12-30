//! `submit_triage` 工具（api-usage §2）：把 triage-analyst 的决策交给调度域校验并执行。
//! 程序只做解析、校验与执行，语义判断在 triage 子代理；每次提交都在 `triage` 流留痕并计次。

use rmcp::handler::server::router::tool::ToolRoute;
use rmcp::schemars::JsonSchema;
use serde::Deserialize;
use serde_json::json;
use std::sync::Arc;

use forge_dispatch::triage::{
    RawTriageDecision, SubmitTriageInput, TriageApplied, submit_decision,
};
use forge_task::update::ScopeDelta;

use crate::errors::ForgeMcpError;
use crate::server::{ForgeServer, ServerCtx};
use crate::tools::claim_tools::session_context_missing;
use crate::tools::spec_tools::{ctx_route, dyn_tool_route};
use crate::tools::task_db_call;

pub const TRIAGE_TOOL_NAMES: [&str; 1] = ["submit_triage"];

pub(crate) fn triage_tool_routes() -> Result<Vec<ToolRoute<ForgeServer>>, ForgeMcpError> {
    Ok(vec![route_submit_triage()?])
}

fn route_submit_triage() -> Result<ToolRoute<ForgeServer>, ForgeMcpError> {
    dyn_tool_route::<SubmitTriageArgs>(
        "submit_triage",
        "Submit a triage decision (add-fix|expand-scope|split-remainder|wait-external|escalate) with full report for a blocked task (3-attempt limit). Hook injects session_id/cwd.",
        ctx_route!(handle_submit_triage),
    )
}

#[derive(Debug, Clone, Deserialize, JsonSchema)]
pub struct SubmitTriageArgs {
    #[schemars(description = "Container slug of the blocked task.")]
    pub slug: String,
    #[schemars(description = "Local id of the blocked task.")]
    pub local_id: String,
    pub decision: TriageDecisionArgs,
    #[schemars(
        description = "Full triage-analyst report body; an empty report is rejected and counted."
    )]
    pub report: String,
    #[schemars(with = "String", description = "Hook-injected; do not fill.")]
    #[serde(default)]
    pub session_id: Option<String>,
    #[schemars(with = "String", description = "Hook-injected; do not fill.")]
    #[serde(default)]
    pub cwd: Option<String>,
    #[schemars(with = "String", description = "Project root (abs path).")]
    #[serde(default)]
    pub project_path: Option<String>,
}

#[derive(Debug, Clone, Default, Deserialize, JsonSchema)]
pub struct ScopeDeltaArg {
    #[serde(default)]
    pub created: Vec<String>,
    #[serde(default)]
    pub modified: Vec<String>,
    #[serde(default)]
    pub removed: Vec<String>,
}

#[derive(Debug, Clone, Default, Deserialize, JsonSchema)]
pub struct TriageDecisionArgs {
    #[schemars(
        description = "One of add-fix / expand-scope / split-remainder / wait-external / escalate."
    )]
    #[serde(default)]
    pub action: Option<String>,
    #[schemars(description = "add-fix / split-remainder: title of the fix / remainder card.")]
    #[serde(default)]
    pub title: Option<String>,
    #[schemars(description = "add-fix / split-remainder: brief of the fix / remainder card.")]
    #[serde(default)]
    pub brief: Option<String>,
    #[schemars(description = "Optional expert override; defaults inherit from the source task.")]
    #[serde(default)]
    pub expert: Option<String>,
    #[schemars(description = "Optional delivery tiers; defaults inherit from the source task.")]
    #[serde(default)]
    pub tiers: Vec<String>,
    #[schemars(
        description = "add-fix / split-remainder: non-empty acceptance criteria of the created card."
    )]
    #[serde(default)]
    pub acceptance_criteria: Vec<String>,
    #[schemars(
        description = "expand-scope: relative path delta (created / modified / removed) to merge into the source task scope."
    )]
    #[serde(default)]
    pub scope_add: Option<ScopeDeltaArg>,
    #[schemars(description = "wait-external: external container slug that must exist.")]
    #[serde(default)]
    pub external_container: Option<String>,
    #[schemars(description = "escalate: escalation note saved with the awaiting-human record.")]
    #[serde(default)]
    pub escalation_note: Option<String>,
}

impl TriageDecisionArgs {
    fn into_domain(self) -> RawTriageDecision {
        RawTriageDecision {
            action: self.action,
            title: self.title,
            brief: self.brief,
            expert: self.expert,
            tiers: self.tiers,
            acceptance_criteria: self.acceptance_criteria,
            scope_add: self.scope_add.map(|delta| ScopeDelta {
                created: delta.created,
                modified: delta.modified,
                removed: delta.removed,
            }),
            external_container: self.external_container,
            escalation_note: self.escalation_note,
        }
    }
}

async fn handle_submit_triage(
    ctx: &ServerCtx,
    args: SubmitTriageArgs,
) -> Result<String, ForgeMcpError> {
    let Some(session_id) = args
        .session_id
        .clone()
        .map(|session| session.trim().to_owned())
        .filter(|session| !session.is_empty())
    else {
        return Err(session_context_missing());
    };
    let cwd = args.cwd.clone().filter(|cwd| !cwd.trim().is_empty());
    let address = ctx
        .resolver
        .resolve(cwd.as_deref().or(args.project_path.as_deref()))?;
    let project_key = address.project_key;
    let slug = args.slug.clone();
    let slug_for_input = slug.clone();
    let local_id = args.local_id.clone();
    let local_id_for_input = local_id.clone();
    let decision = args.decision.clone().into_domain();
    let report = args.report.clone();
    let clock = Arc::clone(&ctx.clock);
    let applied = task_db_call!(ctx, |conn| {
        let mut conn = conn;
        submit_decision(
            &mut conn,
            clock.as_ref(),
            &SubmitTriageInput {
                project_key: &project_key,
                slug: &slug_for_input,
                local_id: &local_id_for_input,
                session_id: &session_id,
                decision: &decision,
                report: &report,
            },
        )
        .map_err(|error| triage_error(&error))
    })?;
    Ok(render_submit_receipt(&slug, &local_id, &applied))
}

/// 四动作成功回执（api-usage §2 原文形制：纯文本三段，不夹 JSON）。
#[must_use]
pub fn render_submit_receipt(slug: &str, local_id: &str, applied: &TriageApplied) -> String {
    let key = format!("{slug}/{local_id}");
    match applied {
        TriageApplied::AddFix {
            card_local_id,
            reused,
        } => {
            let card_line = if *reused {
                format!("- 新建修复卡：{slug}/{card_local_id}（命中任务级去重，复用既有卡）")
            } else {
                format!("- 新建修复卡：{slug}/{card_local_id}")
            };
            [
                format!("✓ 处置已执行：{key}（add-fix）"),
                format!("- 任务键：{key}"),
                "- 动作：add-fix".to_owned(),
                card_line,
                "- 源任务状态：保持受阻，等待修复卡完成后自动恢复".to_owned(),
                next_step(&format!(
                    "调用 claim_task(slug=\"{slug}\") 或直接结束本轮，并按回执派发 worker"
                )),
            ]
            .join("\n")
        }
        TriageApplied::ExpandScope {
            added_count,
            merged_scope_json: _,
        } => [
            format!("✓ 处置已执行：{key}（expand-scope）"),
            format!("- 任务键：{key}"),
            "- 动作：expand-scope".to_owned(),
            format!("- 新增范围路径：{added_count} 条"),
            "- 源任务状态：已恢复为 pending，未派生修复卡".to_owned(),
            next_step(&format!(
                "调用 claim_task(slug=\"{slug}\") 或直接结束本轮，并按回执派发 worker"
            )),
        ]
        .join("\n"),
        TriageApplied::SplitRemainder { card_local_id } => [
            format!("✓ 处置已执行：{key}（split-remainder）"),
            format!("- 任务键：{key}"),
            "- 动作：split-remainder".to_owned(),
            format!("- 新建余量卡：{slug}/{card_local_id}"),
            next_step(&format!(
                "调用 claim_task(slug=\"{slug}\") 或直接结束本轮，并按回执派发 worker"
            )),
        ]
        .join("\n"),
        TriageApplied::WaitExternal {
            external_container,
        } => [
            format!("✓ 处置已执行：{key}（wait-external）"),
            format!("- 任务键：{key}"),
            "- 动作：wait-external".to_owned(),
            format!("- 外部容器：{external_container}"),
            format!("- 任务状态：等待外部容器 {external_container} 完成后恢复"),
            next_step(&format!(
                "调用 claim_task(slug=\"{slug}\") 继续领取本容器其它就绪任务；若本容器无其它就绪任务，请先推进外部容器 {external_container}"
            )),
        ]
        .join("\n"),
        TriageApplied::Escalate { note } => [
            format!("⚠ 处置已上报待裁决：{key}（escalate）"),
            format!("- 任务键：{key}"),
            "- 动作：escalate".to_owned(),
            format!("- 上报说明：{note}"),
            "- 状态：任务保持 blocked 态，已记待裁决（escalated）".to_owned(),
            next_step(
                "将上述上报说明完整转达给用户并暂停该容器调度，不要继续领取；待用户决定并解除阻塞后再恢复",
            ),
        ]
        .join("\n"),
    }
}

fn next_step(action: &str) -> String {
    format!("\n下一步：{action}")
}

/// 错误信封：链深超限按 api-usage 契约给出「改拆余量」指引，其余走单源映射。
fn triage_error(error: &forge_dispatch::errors::DispatchError) -> ForgeMcpError {
    let mapped = ForgeMcpError::from_dispatch(error);
    if error.code() == "ERR_CHAIN_DEPTH_EXCEEDED" {
        return ForgeMcpError::spec_with(
            "ERR_CHAIN_DEPTH_EXCEEDED",
            error.to_string(),
            json!({
                "code": "ERR_CHAIN_DEPTH_EXCEEDED",
                "hint": "修复链已到顶，add-fix 必被拒绝；改拆余量卡（split-remainder）或上浮（escalate）",
            }),
        );
    }
    mapped
}
