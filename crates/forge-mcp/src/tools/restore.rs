//! restore_context 工具：一次取回在某规格上继续工作所需的上下文。只读。
//!
//! 回执为 JSON（api-usage §2.5）：spec 摘要 + doc/goals/transitions/roadmap 各块 +
//! 按当前阶段的下一步指引；`include` 为封闭集（缺省全取），未知值拒绝。

use rmcp::handler::server::router::tool::ToolRoute;
use rmcp::schemars::JsonSchema;
use serde::Deserialize;
use serde_json::{Value, json};

use crate::errors::ForgeMcpError;
use crate::render;
use crate::server::{ForgeServer, ServerCtx};
use crate::tools::spec_tools::{ctx_route, dyn_tool_route};
use forge_spec::repos::spec_status_to_str;

/// restore_context 的注册名。
pub const RESTORE_TOOL_NAME: &str = "restore_context";

pub(crate) fn restore_tool_routes() -> Result<Vec<ToolRoute<ForgeServer>>, ForgeMcpError> {
    Ok(vec![dyn_tool_route::<RestoreContextArgs>(
        RESTORE_TOOL_NAME,
        "Restore working context for one spec in a single read-only call: spec snapshot + doc content + goals with ACs + last 10 transitions + roadmap/milestone position + a next-step hint for the current stage. Unlinked specs return roadmap null; unregistered docs return doc null.",
        ctx_route!(handle_restore_context),
    )?])
}

/// restore_context include 封闭集（缺省全取；未知值拒绝）。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum RestoreInclude {
    /// 文档正文块。
    Doc,
    /// 目标判据块。
    Goals,
    /// 流转台账块。
    Transitions,
    /// 路线图位置块。
    Roadmap,
}

/// restore_context 入参。
#[derive(Debug, Clone, Deserialize, JsonSchema)]
pub struct RestoreContextArgs {
    /// Spec slug。
    #[schemars(description = "Spec slug.")]
    pub slug: String,
    /// include 块选择。
    #[schemars(
        with = "Vec<String>",
        description = "Optional blocks, closed set: doc | goals | transitions | roadmap. Unknown values are rejected. Default = all blocks."
    )]
    #[serde(default)]
    pub include: Option<Vec<RestoreInclude>>,
    /// 项目检出根。
    #[schemars(
        with = "String",
        description = "Optional project root (absolute path). Defaults to the server process working directory."
    )]
    #[serde(default)]
    pub project_path: Option<String>,
}

async fn handle_restore_context(
    ctx: &ServerCtx,
    args: RestoreContextArgs,
) -> Result<String, ForgeMcpError> {
    let address = ctx.resolver.resolve(args.project_path.as_deref())?;
    let include = args.include;
    let project_key = address.project_key.clone();
    let project_root = address.project_root;
    let restored = ctx
        .db
        .call(move |service| {
            service
                .restore_context(&project_key, &args.slug, &project_root)
                .map_err(|e| ForgeMcpError::from_spec(&e))?
                .ok_or_else(|| {
                    ForgeMcpError::spec_with(
                        "ERR_SPEC_NOT_FOUND",
                        format!("spec 不存在：{}", args.slug),
                        serde_json::json!({ "entity": "spec" }),
                    )
                })
        })
        .await?;
    let wants = |block: RestoreInclude| include.as_ref().is_none_or(|list| list.contains(&block));
    let spec_status = restored.spec.spec_status;
    let doc = if wants(RestoreInclude::Doc) {
        restored.doc.map_or(
            Value::Null,
            |d| json!({ "relPath": d.rel_path, "content": d.content }),
        )
    } else {
        Value::Null
    };
    let goals = if wants(RestoreInclude::Goals) {
        json!(restored.goals)
    } else {
        Value::Null
    };
    let transitions = if wants(RestoreInclude::Transitions) {
        json!(restored.transitions)
    } else {
        Value::Null
    };
    let roadmap = if wants(RestoreInclude::Roadmap) {
        json!(restored.roadmap)
    } else {
        Value::Null
    };
    let receipt = json!({
        "spec": {
            "slug": restored.spec.slug,
            "title": restored.spec.title,
            "specStatus": spec_status_to_str(spec_status),
            "tiers": restored.spec.tiers,
        },
        "doc": doc,
        "goals": goals,
        "transitions": transitions,
        "roadmap": roadmap,
        "next": render::next_step_hint(spec_status),
    });
    serde_json::to_string_pretty(&receipt).map_err(|e| ForgeMcpError::serve(e.to_string()))
}
