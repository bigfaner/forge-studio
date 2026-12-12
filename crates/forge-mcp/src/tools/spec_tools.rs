//! 六个规格工具：create_spec / update_spec / replace_spec_goals / query_spec / list_specs / transition_spec。
//!
//! 名字与参数同 dsh 内置工具（transition_spec 不暴露 user_granted），
//! 每工具另收可选 `project_path`。参数用入参结构体 + serde 派生，
//! 解析失败映射 `ERR_TOOL_ARGS_INVALID`。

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

/// 处理器 → 路由闭包的单点：上下文克隆进 future，future 与借用解绑成
/// `'static`（服务端处理器契约）。
macro_rules! ctx_route {
    ($handler:ident) => {
        |server: &ForgeServer, args| {
            let ctx = server.ctx.clone();
            Box::pin(async move { $handler(&ctx, args).await })
        }
    };
}
pub(crate) use ctx_route;

/// 入参 → 路由表的注册面：六个工具按固定清单装配。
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

/// 六个工具的注册名清单（顺序 = 注册序）。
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
        "Create a spec with its full Goal + AC set in one atomic call (spec row + goals + ACs + doc registration + spec.md file; any failure rolls everything back — no half state). Doc path defaults to .forge/specs/{slug}/spec.md. New specs start in draft.",
        ctx_route!(handle_create_spec),
    )
}

fn route_update_spec() -> Result<ToolRoute<ForgeServer>, ForgeMcpError> {
    dyn_tool_route::<UpdateSpecArgs>(
        "update_spec",
        "Update spec fields (title / tiers / doc registration path / milestone link). Rejected when the spec is completed (frozen snapshot) or the doc path collides with another spec.",
        ctx_route!(handle_update_spec),
    )
}

fn route_replace_spec_goals() -> Result<ToolRoute<ForgeServer>, ForgeMcpError> {
    dyn_tool_route::<ReplaceSpecGoalsArgs>(
        "replace_spec_goals",
        "Replace the full Goal + AC set of a spec in one atomic call (delete-and-reinsert under a single transaction). Goal set must not be empty; completed specs are frozen.",
        ctx_route!(handle_replace_spec_goals),
    )
}

fn route_transition_spec() -> Result<ToolRoute<ForgeServer>, ForgeMcpError> {
    dyn_tool_route::<TransitionSpecArgs>(
        "transition_spec",
        "Transition a spec along its state machine (legal edges: draft→awaiting_approval, draft→discarded (human-only), awaiting_approval→approved, awaiting_approval→draft (note required), awaiting_approval→discarded (human-only), approved→in_progress, approved→discarded (human-only), in_progress→awaiting_acceptance, in_progress→discarded (human-only), awaiting_acceptance→completed (human-only), awaiting_acceptance→in_progress (note required), awaiting_acceptance→discarded (human-only), discarded→draft (human-only)). Human-only edges are rejected through the MCP tools — carry them out only after an explicit user decision made outside this channel. return (awaiting_acceptance → in_progress) requires a note. approved→in_progress is an internal mechanical edge with no tool. The transition is written atomically with its ledger entry; the actor is fixed to the conversation tool channel.",
        ctx_route!(handle_transition_spec),
    )
}

fn route_query_spec() -> Result<ToolRoute<ForgeServer>, ForgeMcpError> {
    dyn_tool_route::<QuerySpecArgs>(
        "query_spec",
        "Query one spec: snapshot + goal count by default. include (closed set: goals | acProjection | latestReviews | transitions) expands layers — goals list, per-goal AC projection states (live evaluation), per-goal latest review reports, and the transition ledger tail. Unknown include values are rejected. Read-only with no side effects.",
        ctx_route!(handle_query_spec),
    )
}

fn route_list_specs() -> Result<ToolRoute<ForgeServer>, ForgeMcpError> {
    dyn_tool_route::<ListSpecsArgs>(
        "list_specs",
        "List specs of the current project (ordered by status, then by most recently updated), optionally filtered by status. Read-only.",
        ctx_route!(handle_list_specs),
    )
}

/// 手工路由单点：入参 schema 由入参结构体派生，解析收窄到本层统一映射
/// `ERR_TOOL_ARGS_INVALID`，处理器返回回执文本。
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

/// 工具处理器的回执 future（Send 约束与 rmcp 服务面一致）。
pub(crate) type ReceiptFuture =
    std::pin::Pin<Box<dyn Future<Output = Result<String, ForgeMcpError>> + Send>>;

/// 入参结构体的派生 schema（MCP inputSchema 单源）。
/// 派生失败即装配失败（fail-closed），不落成允许任意参数的空 schema。
pub(crate) fn input_schema<A: JsonSchema + 'static>() -> Result<Arc<JsonObject>, ForgeMcpError> {
    schema_for_input::<A>()
        .map_err(|err| ForgeMcpError::schema_derive(format!("工具入参 schema 派生失败：{err}")))
}

/// 入参解析单点：结构不符映射 `ERR_TOOL_ARGS_INVALID`。
pub(crate) fn parse_args<A: DeserializeOwned>(
    arguments: Option<JsonObject>,
) -> Result<A, ForgeMcpError> {
    serde_json::from_value::<A>(Value::Object(arguments.unwrap_or_default()))
        .map_err(|e| ForgeMcpError::args_invalid(e.to_string()))
}

/// 空串视同缺席（同参照入参纪律）。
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
    Ok(render::update_receipt(&row))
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

// ── 入参结构体（serde 派生 + schemars 派生 inputSchema，字段逐项对齐 dsh schema）──

/// Goal 入参（判据逐字精确存储）。
#[derive(Debug, Clone, Deserialize)]
pub struct GoalArg {
    /// Goal 标题。
    pub title: String,
    /// Goal 简报（可空）。
    #[serde(default)]
    pub brief: Option<String>,
    /// AC 判据文本清单。
    pub acs: Vec<String>,
}

/// Goal 清单 schema：对齐 dsh 的 `{type: array, items: {type: object}}` 形状。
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

/// include 清单 schema：对齐 dsh 的 `{type: array, items: {type: string}}` 形状。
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

/// create_spec 入参。
#[derive(Debug, Clone, Deserialize, JsonSchema)]
pub struct CreateSpecArgs {
    /// Spec slug。
    #[schemars(description = "Spec slug (unique per project).")]
    pub slug: String,
    /// Spec 标题。
    #[schemars(description = "Spec title.")]
    pub title: String,
    /// 交付档位。
    #[schemars(
        with = "Vec<String>",
        description = "Delivery tiers, closed set (legacy four-tier values are accepted and converted on write): ui / public-api / internal-api / function / chore / docs."
    )]
    #[serde(default)]
    pub tiers: Option<Vec<String>>,
    /// Goal 全集。
    #[schemars(schema_with = "goals_schema")]
    pub goals: Vec<GoalArg>,
    /// 文档路径。
    #[schemars(
        with = "String",
        description = "Explicit spec doc path (relative to project root). Defaults to the single-source derivation .forge/specs/{slug}/spec.md."
    )]
    #[serde(default)]
    pub doc_path: Option<String>,
    /// 文档全文。
    #[schemars(
        with = "String",
        description = "Optional full spec doc markdown; defaults to a rendered Goals/AC outline."
    )]
    #[serde(default)]
    pub doc_content: Option<String>,
    /// 挂链 milestone。
    #[schemars(
        with = "String",
        description = "Optional milestone link (roadmaps proposal): the milestone must exist in this project; linkability is guarded by the service layer."
    )]
    #[serde(default)]
    pub milestone_id: Option<String>,
    /// 项目检出根。
    #[schemars(
        with = "String",
        description = "Optional project root (absolute path). Defaults to the server process working directory."
    )]
    #[serde(default)]
    pub project_path: Option<String>,
}

/// update_spec 入参。
#[derive(Debug, Clone, Deserialize, JsonSchema)]
pub struct UpdateSpecArgs {
    /// Spec slug。
    #[schemars(description = "Spec slug.")]
    pub slug: String,
    /// 新标题。
    #[schemars(with = "String", description = "New title (optional).")]
    #[serde(default)]
    pub title: Option<String>,
    /// 新档位。
    #[schemars(
        with = "Vec<String>",
        description = "New delivery tiers (optional; closed set, legacy four-tier values are accepted and converted on write): ui / public-api / internal-api / function / chore / docs."
    )]
    #[serde(default)]
    pub tiers: Option<Vec<String>>,
    /// 新文档路径。
    #[schemars(
        with = "String",
        description = "New spec doc registration path (optional; old doc file is kept)."
    )]
    #[serde(default)]
    pub doc_path: Option<String>,
    /// 新挂链。
    #[schemars(
        with = "String",
        description = "New milestone link (optional; linkability guarded by the service layer — same gate as create_spec)."
    )]
    #[serde(default)]
    pub milestone_id: Option<String>,
    /// 项目检出根。
    #[schemars(
        with = "String",
        description = "Optional project root (absolute path). Defaults to the server process working directory."
    )]
    #[serde(default)]
    pub project_path: Option<String>,
}

/// replace_spec_goals 入参。
#[derive(Debug, Clone, Deserialize, JsonSchema)]
pub struct ReplaceSpecGoalsArgs {
    /// Spec slug。
    #[schemars(description = "Spec slug.")]
    pub slug: String,
    /// Goal 全集。
    #[schemars(schema_with = "goals_schema")]
    pub goals: Vec<GoalArg>,
    /// 项目检出根。
    #[schemars(
        with = "String",
        description = "Optional project root (absolute path). Defaults to the server process working directory."
    )]
    #[serde(default)]
    pub project_path: Option<String>,
}

/// transition_spec 目标态（七态封闭词表）。
#[derive(Debug, Clone, Copy, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum TransitionTarget {
    /// 草稿。
    Draft,
    /// 待评审。
    AwaitingApproval,
    /// 已批准。
    Approved,
    /// 实现中。
    InProgress,
    /// 待验收。
    AwaitingAcceptance,
    /// 已完成。
    Completed,
    /// 已废弃。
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

/// transition_spec 入参（dsh 的 user_granted 不暴露）。
#[derive(Debug, Clone, Deserialize, JsonSchema)]
pub struct TransitionSpecArgs {
    /// Spec slug。
    #[schemars(description = "Spec slug.")]
    pub slug: String,
    /// 目标态。
    #[schemars(
        with = "String",
        description = "Target status: draft | awaiting_approval | approved | in_progress | awaiting_acceptance | completed | discarded. Human-only edges (any →discarded, awaiting_acceptance→completed, discarded→draft restore) are rejected through the MCP tools."
    )]
    pub to: TransitionTarget,
    /// 流转理由。
    #[schemars(
        with = "String",
        description = "Transition note; REQUIRED on return (awaiting_acceptance → in_progress) — missing note is rejected."
    )]
    #[serde(default)]
    pub note: Option<String>,
    /// 项目检出根。
    #[schemars(
        with = "String",
        description = "Optional project root (absolute path). Defaults to the server process working directory."
    )]
    #[serde(default)]
    pub project_path: Option<String>,
}

/// query_spec include 封闭集。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum QueryInclude {
    /// 目标全集。
    Goals,
    /// AC 投影。
    AcProjection,
    /// 最近评审。
    LatestReviews,
    /// 流转台账。
    Transitions,
}

/// query_spec 入参。
#[derive(Debug, Clone, Deserialize, JsonSchema)]
pub struct QuerySpecArgs {
    /// Spec slug。
    #[schemars(description = "Spec slug.")]
    pub slug: String,
    /// include 扩展。
    #[schemars(schema_with = "include_schema")]
    #[serde(default)]
    pub include: Option<Vec<QueryInclude>>,
    /// 项目检出根。
    #[schemars(
        with = "String",
        description = "Optional project root (absolute path). Defaults to the server process working directory."
    )]
    #[serde(default)]
    pub project_path: Option<String>,
}

/// list_specs 状态过滤（七态封闭词表）。
#[derive(Debug, Clone, Copy, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum StatusFilter {
    /// 草稿。
    Draft,
    /// 待评审。
    AwaitingApproval,
    /// 已批准。
    Approved,
    /// 实现中。
    InProgress,
    /// 待验收。
    AwaitingAcceptance,
    /// 已完成。
    Completed,
    /// 已废弃。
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

/// list_specs 入参。
#[derive(Debug, Clone, Default, Deserialize, JsonSchema)]
pub struct ListSpecsArgs {
    /// 状态过滤。
    #[schemars(
        with = "String",
        description = "Optional status filter: draft | awaiting_approval | approved | in_progress | awaiting_acceptance | completed | discarded. Omit for all."
    )]
    #[serde(default)]
    pub status_filter: Option<StatusFilter>,
    /// 项目检出根。
    #[schemars(
        with = "String",
        description = "Optional project root (absolute path). Defaults to the server process working directory."
    )]
    #[serde(default)]
    pub project_path: Option<String>,
}

#[cfg(test)]
mod tests {
    use rmcp::schemars::JsonSchema;

    use super::{ForgeMcpError, ReceiptFuture, dyn_tool_route, input_schema};

    /// 根 schema 非 object 的入参类型（触发派生校验失败的最小构造）。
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
