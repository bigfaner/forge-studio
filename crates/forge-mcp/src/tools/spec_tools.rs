use std::borrow::Cow;
use std::future::Future;
use std::sync::Arc;

use forge_spec::doc_writer::{FsDocWriter, spec_doc_rel_path};
use forge_spec::machines::SpecStatus;
use forge_spec::specs::{
    CreateSpecInput, GoalInput, MilestoneLink, ReplaceGoalsInput, UpdateSpecInput,
};
use rmcp::handler::server::common::schema_for_input;
use rmcp::handler::server::router::tool::ToolRoute;
use rmcp::handler::server::tool::ToolCallContext;
use rmcp::model::{CallToolResponse, CallToolResult, ContentBlock, JsonObject, Tool};
use rmcp::schemars::JsonSchema;
use serde::Deserialize;
use serde::de::DeserializeOwned;
use serde_json::Value;

use crate::errors::ForgeMcpError;
use crate::render;
use crate::server::{ForgeServer, ServerCtx};

macro_rules! ctx_route {
    ($handler:ident) => {
        |server: &ForgeServer, args| {
            let ctx = server.ctx.clone();
            Box::pin(async move { $handler(&ctx, args).await })
        }
    };
}
pub(crate) use ctx_route;

pub(crate) fn spec_tool_routes() -> Result<Vec<ToolRoute<ForgeServer>>, ForgeMcpError> {
    Ok(vec![
        route_create_spec()?,
        route_update_spec()?,
        route_replace_spec_goals()?,
        route_transition_spec()?,
        route_query_spec()?,
        route_list_specs()?,
    ])
}

pub const SPEC_TOOL_NAMES: [&str; 6] = [
    "create_spec",
    "update_spec",
    "replace_spec_goals",
    "transition_spec",
    "query_spec",
    "list_specs",
];

fn route_create_spec() -> Result<ToolRoute<ForgeServer>, ForgeMcpError> {
    dyn_tool_route::<CreateSpecArgs>(
        "create_spec",
        "Atomically create a draft spec with its full Goal+AC set and spec.md doc.",
        ctx_route!(handle_create_spec),
    )
}

fn route_update_spec() -> Result<ToolRoute<ForgeServer>, ForgeMcpError> {
    dyn_tool_route::<UpdateSpecArgs>(
        "update_spec",
        "Update spec title/tiers/doc_path/milestone_id (rejected when completed).",
        ctx_route!(handle_update_spec),
    )
}

fn route_replace_spec_goals() -> Result<ToolRoute<ForgeServer>, ForgeMcpError> {
    dyn_tool_route::<ReplaceSpecGoalsArgs>(
        "replace_spec_goals",
        "Atomically replace a spec's full Goal+AC set (non-empty; rejected when completed).",
        ctx_route!(handle_replace_spec_goals),
    )
}

fn route_transition_spec() -> Result<ToolRoute<ForgeServer>, ForgeMcpError> {
    dyn_tool_route::<TransitionSpecArgs>(
        "transition_spec",
        "Transition spec state (draft→awaiting_approval→approved→in_progress→awaiting_acceptance; return edges require note; →completed/→discarded/restore are human-only).",
        ctx_route!(handle_transition_spec),
    )
}

fn route_query_spec() -> Result<ToolRoute<ForgeServer>, ForgeMcpError> {
    dyn_tool_route::<QuerySpecArgs>(
        "query_spec",
        "Query one spec snapshot. Optional include: goals | acProjection | latestReviews | transitions. Read-only.",
        ctx_route!(handle_query_spec),
    )
}

fn route_list_specs() -> Result<ToolRoute<ForgeServer>, ForgeMcpError> {
    dyn_tool_route::<ListSpecsArgs>(
        "list_specs",
        "List project specs, optionally filtered by status. Read-only.",
        ctx_route!(handle_list_specs),
    )
}

pub(crate) fn dyn_tool_route<A>(
    name: &'static str,
    description: &'static str,
    handler: impl Fn(&ForgeServer, A) -> ReceiptFuture + Send + Sync + 'static,
) -> Result<ToolRoute<ForgeServer>, ForgeMcpError>
where
    A: DeserializeOwned + JsonSchema + Send + 'static,
{
    let attr = Tool::new(
        Cow::Borrowed(name),
        Cow::Borrowed(description),
        input_schema::<A>()?,
    );
    let handler = Arc::new(handler);
    Ok(ToolRoute::new_dyn(
        attr,
        move |call: ToolCallContext<ForgeServer>| {
            let handler = Arc::clone(&handler);
            Box::pin(async move {
                let args: A = parse_args(call.arguments)?;
                let receipt = handler(call.service, args).await?;
                Ok(CallToolResponse::Complete(CallToolResult::success(vec![
                    ContentBlock::text(receipt),
                ])))
            })
        },
    ))
}

pub(crate) type ReceiptFuture =
    std::pin::Pin<Box<dyn Future<Output = Result<String, ForgeMcpError>> + Send>>;

pub(crate) fn input_schema<A: JsonSchema + 'static>() -> Result<Arc<JsonObject>, ForgeMcpError> {
    let raw = schema_for_input::<A>()
        .map_err(|err| ForgeMcpError::schema_derive(format!("工具入参 schema 派生失败：{err}")))?;
    let mut obj = (*raw).clone();
    flatten_schema(&mut obj);
    Ok(Arc::new(obj))
}

fn flatten_schema(root: &mut JsonObject) {
    root.remove("$schema");
    let defs = root
        .remove("$defs")
        .and_then(|v| match v {
            Value::Object(map) => Some(map),
            _ => None,
        })
        .unwrap_or_default();
    let mut value = Value::Object(std::mem::take(root));
    inline_value(&mut value, &defs, 0);
    if let Value::Object(map) = value {
        *root = map;
    }
}

fn inline_value(value: &mut Value, defs: &JsonObject, depth: usize) {
    if depth > 16 {
        return;
    }
    match value {
        Value::Array(items) => {
            for item in items {
                inline_value(item, defs, depth + 1);
            }
        }
        Value::Object(map) => {
            if expand_ref_or_nullable(map, defs) {
                inline_value(value, defs, depth + 1);
                return;
            }
            if matches!(map.get("default"), Some(Value::Null)) {
                map.remove("default");
            }
            collapse_nullable_type(map);
            for child in map.values_mut() {
                inline_value(child, defs, depth + 1);
            }
        }
        _ => {}
    }
}

fn expand_ref_or_nullable(map: &mut JsonObject, defs: &JsonObject) -> bool {
    if let Some(target) = map
        .get("$ref")
        .and_then(Value::as_str)
        .and_then(|r| r.strip_prefix("#/$defs/"))
        .and_then(|name| defs.get(name))
        .and_then(Value::as_object)
        .cloned()
    {
        map.remove("$ref");
        merge_into(map, target);
        return true;
    }

    if let Some(branch) = single_non_null_any_of(map) {
        map.remove("anyOf");
        merge_into(map, branch);
        return true;
    }

    false
}

fn single_non_null_any_of(map: &JsonObject) -> Option<JsonObject> {
    let variants = map.get("anyOf")?.as_array()?;
    let non_null: Vec<&Value> = variants
        .iter()
        .filter(|v| {
            v.as_object()
                .and_then(|o| o.get("type"))
                .and_then(Value::as_str)
                != Some("null")
        })
        .collect();
    if non_null.len() == 1 && non_null.len() < variants.len() {
        return non_null[0].as_object().cloned();
    }
    None
}

fn merge_into(map: &mut JsonObject, mut base: JsonObject) {
    for (k, v) in std::mem::take(map) {
        base.insert(k, v);
    }
    *map = base;
}

fn collapse_nullable_type(map: &mut JsonObject) {
    let Some(types) = map.get("type").and_then(Value::as_array) else {
        return;
    };
    let non_null: Vec<&str> = types
        .iter()
        .filter_map(Value::as_str)
        .filter(|t| *t != "null")
        .collect();
    if non_null.len() == 1 {
        map.insert("type".to_owned(), Value::String(non_null[0].to_owned()));
    }
}

pub(crate) fn parse_args<A: DeserializeOwned>(
    arguments: Option<JsonObject>,
) -> Result<A, ForgeMcpError> {
    serde_json::from_value::<A>(Value::Object(arguments.unwrap_or_default()))
        .map_err(|e| ForgeMcpError::args_invalid(e.to_string()))
}

pub(crate) fn non_empty(value: Option<String>) -> Option<String> {
    value.filter(|v| !v.is_empty())
}

fn goal_inputs(goals: Vec<GoalArg>) -> Vec<GoalInput> {
    goals
        .into_iter()
        .map(|g| GoalInput {
            title: g.title,
            brief: g.brief,
            acs: g.acs,
        })
        .collect()
}

async fn handle_create_spec(
    ctx: &ServerCtx,
    args: CreateSpecArgs,
) -> Result<String, ForgeMcpError> {
    let address = ctx.resolver.resolve(args.project_path.as_deref())?;
    let now = ctx.clock.now();
    let doc_rel_path = non_empty(args.doc_path);
    let doc_path = match &doc_rel_path {
        Some(path) => path.clone(),
        None => spec_doc_rel_path(&args.slug).map_err(|e| ForgeMcpError::from_spec(&e))?,
    };
    let input = CreateSpecInput {
        project_key: address.project_key.clone(),
        slug: args.slug,
        title: args.title,
        tiers: args.tiers,
        goals: goal_inputs(args.goals),
        doc_rel_path: doc_rel_path.clone(),
        doc_content: non_empty(args.doc_content),
        milestone_id: non_empty(args.milestone_id),
    };
    let project_root = address.project_root.clone();
    let row = ctx
        .db
        .call(move |service| {
            let writer = FsDocWriter { project_root };
            service
                .create_spec(&input, &writer, now)
                .map_err(|e| ForgeMcpError::from_spec(&e))
        })
        .await?;
    Ok(render::create_receipt(&row, &doc_path))
}

async fn handle_update_spec(
    ctx: &ServerCtx,
    args: UpdateSpecArgs,
) -> Result<String, ForgeMcpError> {
    let address = ctx.resolver.resolve(args.project_path.as_deref())?;
    let now = ctx.clock.now();
    let milestone_id = match non_empty(args.milestone_id) {
        Some(id) => MilestoneLink::Set(id),
        None => MilestoneLink::Keep,
    };
    let slug = args.slug.clone();
    let input = UpdateSpecInput {
        project_key: address.project_key.clone(),
        slug: args.slug,
        title: non_empty(args.title),
        tiers: args.tiers,
        doc_rel_path: non_empty(args.doc_path),
        milestone_id,
    };
    let project_root = address.project_root.clone();
    let row = ctx
        .db
        .call(move |service| {
            let writer = FsDocWriter { project_root };
            service
                .update_spec(&input, &writer, now)
                .map_err(|e| ForgeMcpError::from_spec(&e))
        })
        .await?;
    let advance = advance_goals_after_write(ctx, &address.project_key, &slug).await;
    Ok(render::update_receipt(&row, &advance))
}

/// 写动作后按 AC 投影重算目标状态：结算早于联动交付的容器靠这一步补推进。
async fn advance_goals_after_write(ctx: &ServerCtx, project_key: &str, slug: &str) -> Vec<String> {
    let clock = Arc::clone(&ctx.clock);
    let (project_key, slug) = (project_key.to_owned(), slug.to_owned());
    ctx.db
        .call(move |service| {
            let shared = service.shared_conn();
            let guard = shared
                .lock()
                .map_err(|_| ForgeMcpError::poisoned_lock("连接锁中毒：目标推进未执行"))?;
            forge_dispatch::linkage::advance_on_settlement(
                &guard,
                clock.as_ref(),
                &project_key,
                &slug,
            )
            .map_err(|e| ForgeMcpError::from_dispatch(&e))
        })
        .await
        .unwrap_or_else(|error| vec![format!("目标推进失败：{error}")])
}

async fn handle_replace_spec_goals(
    ctx: &ServerCtx,
    args: ReplaceSpecGoalsArgs,
) -> Result<String, ForgeMcpError> {
    let address = ctx.resolver.resolve(args.project_path.as_deref())?;
    let now = ctx.clock.now();
    let input = ReplaceGoalsInput {
        project_key: address.project_key.clone(),
        slug: args.slug,
        goals: goal_inputs(args.goals),
    };
    let project_root = address.project_root.clone();
    let row = ctx
        .db
        .call(move |service| {
            let writer = FsDocWriter { project_root };
            service
                .replace_goals(&input, &writer, now)
                .map_err(|e| ForgeMcpError::from_spec(&e))
        })
        .await?;
    Ok(render::replace_goals_receipt(&row))
}

async fn handle_transition_spec(
    ctx: &ServerCtx,
    args: TransitionSpecArgs,
) -> Result<String, ForgeMcpError> {
    let address = ctx.resolver.resolve(args.project_path.as_deref())?;
    let now = ctx.clock.now();
    let to = SpecStatus::from(args.to);
    let note = non_empty(args.note);
    let project_key = address.project_key.clone();
    let slug = args.slug;
    let project_root = address.project_root.clone();
    let (row, from_status) = ctx
        .db
        .call(move |service| {
            let writer = FsDocWriter { project_root };
            crate::gate::transition_spec(
                service,
                &writer,
                &project_key,
                &slug,
                to,
                note.as_deref(),
                now,
            )
        })
        .await?;
    Ok(render::transition_receipt(&from_status, &row))
}

async fn handle_query_spec(ctx: &ServerCtx, args: QuerySpecArgs) -> Result<String, ForgeMcpError> {
    let address = ctx.resolver.resolve(args.project_path.as_deref())?;
    let with_goals = args
        .include
        .as_ref()
        .is_some_and(|list| list.contains(&QueryInclude::Goals));
    let with_transitions = args
        .include
        .as_ref()
        .is_some_and(|list| list.contains(&QueryInclude::Transitions));
    let project_key = address.project_key.clone();
    let detail = ctx
        .db
        .call(move |service| {
            service
                .get_spec(&project_key, &args.slug)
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
    let goal_lines = if with_goals {
        detail
            .goals
            .iter()
            .flat_map(|goal| {
                let mut lines = vec![format!(
                    "  - #{} {} [{}]",
                    goal.goal.sort_key, goal.goal.title, goal.goal.goal_status
                )];
                for ac in &goal.acs {
                    lines.push(format!("    - AC: {}", ac.criterion));
                }
                lines
            })
            .collect::<Vec<_>>()
    } else {
        Vec::new()
    };
    let doc_rel_path = detail.doc.as_ref().map(|doc| doc.rel_path.clone());
    Ok(render::query_receipt(
        &detail.spec,
        detail.goals.len(),
        &goal_lines,
        doc_rel_path.as_deref(),
        &detail.transitions,
        with_transitions,
    ))
}

async fn handle_list_specs(ctx: &ServerCtx, args: ListSpecsArgs) -> Result<String, ForgeMcpError> {
    let address = ctx.resolver.resolve(args.project_path.as_deref())?;
    let status_filter = args.status_filter.map(|f| vec![SpecStatus::from(f)]);
    let project_key = address.project_key.clone();
    let rows = ctx
        .db
        .call(move |service| {
            service
                .list_specs(&project_key, status_filter.as_deref())
                .map_err(|e| ForgeMcpError::from_spec(&e))
        })
        .await?;
    Ok(render::list_receipt(&rows))
}

#[derive(Debug, Clone, Deserialize)]
pub struct GoalArg {
    pub title: String,
    #[serde(default)]
    pub brief: Option<String>,
    pub acs: Vec<String>,
}

fn goals_schema(_generator: &mut schemars::SchemaGenerator) -> schemars::Schema {
    rmcp::schemars::json_schema!({
        "type": "array",
        "items": {
            "type": "object",
            "description": "Full Goal set with ACs, passed in one call: [{title, brief?, acs: [criterion, ...]}]. Goals+ACs land atomically — no scattered follow-up calls."
        },
        "description": "Full Goal set with ACs, passed in one call: [{title, brief?, acs: [criterion, ...]}]. Goals+ACs land atomically — no scattered follow-up calls."
    })
}

fn include_schema(_generator: &mut schemars::SchemaGenerator) -> schemars::Schema {
    rmcp::schemars::json_schema!({
        "type": "array",
        "items": {
            "type": "string",
            "description": "Optional expansions, closed set: goals | acProjection | latestReviews | transitions. Unknown values are rejected. Default = spec snapshot + goal count; acProjection nests per-goal AC states; latestReviews nests per-goal latest review reports."
        },
        "description": "Optional expansions, closed set: goals | acProjection | latestReviews | transitions. Unknown values are rejected. Default = spec snapshot + goal count; acProjection nests per-goal AC states; latestReviews nests per-goal latest review reports."
    })
}

#[derive(Debug, Clone, Deserialize, JsonSchema)]
pub struct CreateSpecArgs {
    #[schemars(description = "Spec slug (unique per project).")]
    pub slug: String,
    #[schemars(description = "Spec title.")]
    pub title: String,
    #[schemars(
        with = "Vec<String>",
        description = "Delivery tiers, closed set (legacy four-tier values are accepted and converted on write): ui / public-api / internal-api / function / chore / docs."
    )]
    #[serde(default)]
    pub tiers: Option<Vec<String>>,
    /// Goal 全集。
    #[schemars(schema_with = "goals_schema")]
    pub goals: Vec<GoalArg>,
    #[schemars(
        with = "String",
        description = "Explicit spec doc path (relative to project root). Defaults to the single-source derivation .forge/specs/{slug}/spec.md."
    )]
    #[serde(default)]
    pub doc_path: Option<String>,
    #[schemars(
        with = "String",
        description = "Optional full spec doc markdown; defaults to a rendered Goals/AC outline."
    )]
    #[serde(default)]
    pub doc_content: Option<String>,
    #[schemars(
        with = "String",
        description = "Optional milestone link (roadmaps proposal): the milestone must exist in this project; linkability is guarded by the service layer."
    )]
    #[serde(default)]
    pub milestone_id: Option<String>,
    #[schemars(with = "String", description = "Project root (abs path).")]
    #[serde(default)]
    pub project_path: Option<String>,
}

#[derive(Debug, Clone, Deserialize, JsonSchema)]
pub struct UpdateSpecArgs {
    #[schemars(description = "Spec slug.")]
    pub slug: String,
    #[schemars(with = "String", description = "New title (optional).")]
    #[serde(default)]
    pub title: Option<String>,
    #[schemars(
        with = "Vec<String>",
        description = "New delivery tiers (optional; closed set, legacy four-tier values are accepted and converted on write): ui / public-api / internal-api / function / chore / docs."
    )]
    #[serde(default)]
    pub tiers: Option<Vec<String>>,
    #[schemars(
        with = "String",
        description = "New spec doc registration path (optional; old doc file is kept)."
    )]
    #[serde(default)]
    pub doc_path: Option<String>,
    #[schemars(
        with = "String",
        description = "New milestone link (optional; linkability guarded by the service layer — same gate as create_spec)."
    )]
    #[serde(default)]
    pub milestone_id: Option<String>,
    #[schemars(with = "String", description = "Project root (abs path).")]
    #[serde(default)]
    pub project_path: Option<String>,
}

#[derive(Debug, Clone, Deserialize, JsonSchema)]
pub struct ReplaceSpecGoalsArgs {
    #[schemars(description = "Spec slug.")]
    pub slug: String,
    /// Goal 全集。
    #[schemars(schema_with = "goals_schema")]
    pub goals: Vec<GoalArg>,
    #[schemars(with = "String", description = "Project root (abs path).")]
    #[serde(default)]
    pub project_path: Option<String>,
}

#[derive(Debug, Clone, Copy, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum TransitionTarget {
    Draft,
    AwaitingApproval,
    Approved,
    InProgress,
    AwaitingAcceptance,
    Completed,
    Discarded,
}

impl From<TransitionTarget> for SpecStatus {
    fn from(value: TransitionTarget) -> Self {
        match value {
            TransitionTarget::Draft => Self::Draft,
            TransitionTarget::AwaitingApproval => Self::AwaitingApproval,
            TransitionTarget::Approved => Self::Approved,
            TransitionTarget::InProgress => Self::InProgress,
            TransitionTarget::AwaitingAcceptance => Self::AwaitingAcceptance,
            TransitionTarget::Completed => Self::Completed,
            TransitionTarget::Discarded => Self::Discarded,
        }
    }
}

#[derive(Debug, Clone, Deserialize, JsonSchema)]
pub struct TransitionSpecArgs {
    #[schemars(description = "Spec slug.")]
    pub slug: String,
    #[schemars(
        with = "String",
        description = "Target status: draft | awaiting_approval | approved | in_progress | awaiting_acceptance | completed | discarded. Human-only edges (any →discarded, awaiting_acceptance→completed, discarded→draft restore) are rejected through the MCP tools."
    )]
    pub to: TransitionTarget,
    #[schemars(
        with = "String",
        description = "Transition note; REQUIRED on return (awaiting_acceptance → in_progress) — missing note is rejected."
    )]
    #[serde(default)]
    pub note: Option<String>,
    #[schemars(with = "String", description = "Project root (abs path).")]
    #[serde(default)]
    pub project_path: Option<String>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum QueryInclude {
    Goals,
    AcProjection,
    LatestReviews,
    Transitions,
}

#[derive(Debug, Clone, Deserialize, JsonSchema)]
pub struct QuerySpecArgs {
    #[schemars(description = "Spec slug.")]
    pub slug: String,
    /// include 扩展。
    #[schemars(schema_with = "include_schema")]
    #[serde(default)]
    pub include: Option<Vec<QueryInclude>>,
    #[schemars(with = "String", description = "Project root (abs path).")]
    #[serde(default)]
    pub project_path: Option<String>,
}

#[derive(Debug, Clone, Copy, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum StatusFilter {
    Draft,
    AwaitingApproval,
    Approved,
    InProgress,
    AwaitingAcceptance,
    Completed,
    Discarded,
}

impl From<StatusFilter> for SpecStatus {
    fn from(value: StatusFilter) -> Self {
        match value {
            StatusFilter::Draft => Self::Draft,
            StatusFilter::AwaitingApproval => Self::AwaitingApproval,
            StatusFilter::Approved => Self::Approved,
            StatusFilter::InProgress => Self::InProgress,
            StatusFilter::AwaitingAcceptance => Self::AwaitingAcceptance,
            StatusFilter::Completed => Self::Completed,
            StatusFilter::Discarded => Self::Discarded,
        }
    }
}

#[derive(Debug, Clone, Default, Deserialize, JsonSchema)]
pub struct ListSpecsArgs {
    #[schemars(
        with = "String",
        description = "Optional status filter: draft | awaiting_approval | approved | in_progress | awaiting_acceptance | completed | discarded. Omit for all."
    )]
    #[serde(default)]
    pub status_filter: Option<StatusFilter>,
    #[schemars(with = "String", description = "Project root (abs path).")]
    #[serde(default)]
    pub project_path: Option<String>,
}

#[cfg(test)]
mod tests {
    use rmcp::schemars::JsonSchema;

    use super::{ForgeMcpError, ReceiptFuture, dyn_tool_route, input_schema};

    #[derive(JsonSchema, serde::Deserialize)]
    #[schemars(transparent)]
    struct NonObjectRootArgs(
        #[expect(dead_code, reason = "字段值不被读取，仅其 schema 形状参与派生")] String,
    );

    #[test]
    fn schema_derive_failure_maps_to_structured_error_not_empty_schema() {
        let err = input_schema::<NonObjectRootArgs>().expect_err("非 object 根应派生失败");
        assert_eq!(err.code, "ERR_MCP_SCHEMA_DERIVE", "{err:?}");
    }

    #[test]
    fn route_assembly_fails_closed_on_schema_derive_failure() {
        let result = dyn_tool_route::<NonObjectRootArgs>(
            "ghost_tool",
            "never registered",
            |_server, _args| -> ReceiptFuture {
                Box::pin(std::future::ready(Ok::<String, ForgeMcpError>(
                    String::new(),
                )))
            },
        );
        let err = result.expect_err("schema 派生失败应让装配失败");
        assert_eq!(err.code, "ERR_MCP_SCHEMA_DERIVE", "{err:?}");
    }
}
