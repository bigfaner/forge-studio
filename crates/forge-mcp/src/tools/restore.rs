use rmcp::handler::server::router::tool::ToolRoute;
use rmcp::schemars::JsonSchema;
use serde::Deserialize;
use serde_json::{Value, json};

use crate::errors::ForgeMcpError;
use crate::render;
use crate::server::{ForgeServer, ServerCtx};
use crate::tools::spec_tools::{ctx_route, dyn_tool_route};
use forge_spec::repos::spec_status_to_str;

pub const RESTORE_TOOL_NAME: &str = "restore_context";

pub(crate) fn restore_tool_routes() -> Result<Vec<ToolRoute<ForgeServer>>, ForgeMcpError> {
    Ok(vec![dyn_tool_route::<RestoreContextArgs>(
        RESTORE_TOOL_NAME,
        "Restore working context for one spec in a single read-only call: spec snapshot + doc content + goals with ACs + last 10 transitions + roadmap/milestone position + a next-step hint for the current stage. Unlinked specs return roadmap null; unregistered docs return doc null.",
        ctx_route!(handle_restore_context),
    )?])
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum RestoreInclude {
    Doc,
    Goals,
    Transitions,
    Roadmap,
}

#[derive(Debug, Clone, Deserialize, JsonSchema)]
pub struct RestoreContextArgs {
    #[schemars(description = "Spec slug.")]
    pub slug: String,
    #[schemars(
        with = "Vec<String>",
        description = "Optional blocks, closed set: doc | goals | transitions | roadmap. Unknown values are rejected. Default = all blocks."
    )]
    #[serde(default)]
    pub include: Option<Vec<RestoreInclude>>,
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
