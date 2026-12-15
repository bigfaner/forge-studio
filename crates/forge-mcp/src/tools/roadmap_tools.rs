use forge_spec::machines::ObjectiveStatus;
use forge_spec::repos::{RoadmapRow, objective_status_to_str};
use forge_spec::roadmap::{
    AcEntryInput, CreateRoadmapInput, TransitionRoadmapInput, UpdateRoadmapInput,
};
use forge_spec::specs::TransitionActor;
use rmcp::handler::server::router::tool::ToolRoute;
use rmcp::schemars::JsonSchema;
use serde::Deserialize;

use crate::errors::ForgeMcpError;
use crate::server::{ForgeServer, ServerCtx};
use crate::tools::spec_tools::{ctx_route, dyn_tool_route, non_empty};
use crate::tools::{gate_roadmap_transition, unknown_roadmap};

pub(crate) fn roadmap_tool_routes() -> Result<Vec<ToolRoute<ForgeServer>>, ForgeMcpError> {
    Ok(vec![
        route_create_roadmap()?,
        route_update_roadmap()?,
        route_transition_roadmap()?,
        route_query_roadmap()?,
        route_list_roadmaps()?,
    ])
}

pub const ROADMAP_TOOL_NAMES: [&str; 5] = [
    "create_roadmap",
    "update_roadmap",
    "transition_roadmap",
    "query_roadmap",
    "list_roadmaps",
];

fn route_create_roadmap() -> Result<ToolRoute<ForgeServer>, ForgeMcpError> {
    dyn_tool_route::<CreateRoadmapArgs>(
        "create_roadmap",
        "Create a top-level roadmap with optional product-level ACs (starts pending).",
        ctx_route!(handle_create_roadmap),
    )
}

fn route_update_roadmap() -> Result<ToolRoute<ForgeServer>, ForgeMcpError> {
    dyn_tool_route::<UpdateRoadmapArgs>(
        "update_roadmap",
        "Update roadmap fields (title/brief/ac_json full replacement).",
        ctx_route!(handle_update_roadmap),
    )
}

fn route_transition_roadmap() -> Result<ToolRoute<ForgeServer>, ForgeMcpError> {
    dyn_tool_route::<TransitionRoadmapArgs>(
        "transition_roadmap",
        "Transition roadmap state (pending→in_progress→awaiting_acceptance; awaiting_acceptance→in_progress requires note; →completed is human-only).",
        ctx_route!(handle_transition_roadmap),
    )
}

fn route_query_roadmap() -> Result<ToolRoute<ForgeServer>, ForgeMcpError> {
    dyn_tool_route::<QueryRoadmapArgs>(
        "query_roadmap",
        "Query one roadmap snapshot and milestones. Optional include: achievement. Read-only.",
        ctx_route!(handle_query_roadmap),
    )
}

fn route_list_roadmaps() -> Result<ToolRoute<ForgeServer>, ForgeMcpError> {
    dyn_tool_route::<ListRoadmapArgs>(
        "list_roadmaps",
        "List roadmaps of the project. Read-only.",
        ctx_route!(handle_list_roadmaps),
    )
}

async fn handle_create_roadmap(
    ctx: &ServerCtx,
    args: CreateRoadmapArgs,
) -> Result<String, ForgeMcpError> {
    let address = ctx.resolver.resolve(args.project_path.as_deref())?;
    let now = ctx.clock.now();
    let input = CreateRoadmapInput {
        project_key: address.project_key.clone(),
        slug: args.slug.clone(),
        title: args.title,
        brief: non_empty(args.brief),
        ac_entries: ac_entries_roadmap(args.ac_json.as_deref()),
    };
    let row = ctx
        .db
        .call(move |service| {
            service
                .create_roadmap(&input, now)
                .map_err(|e| ForgeMcpError::from_spec(&e))
        })
        .await?;
    Ok(receipts::created(&row))
}

async fn handle_update_roadmap(
    ctx: &ServerCtx,
    args: UpdateRoadmapArgs,
) -> Result<String, ForgeMcpError> {
    let address = ctx.resolver.resolve(args.project_path.as_deref())?;
    let now = ctx.clock.now();
    let input = UpdateRoadmapInput {
        project_key: address.project_key.clone(),
        slug: args.slug.clone(),
        title: non_empty(args.title),
        brief: non_empty(args.brief),
        ac_entries: ac_entries_roadmap(args.ac_json.as_deref()),
    };
    let row = ctx
        .db
        .call(move |service| {
            service
                .update_roadmap(&input, now)
                .map_err(|e| ForgeMcpError::from_spec(&e))
        })
        .await?;
    Ok(receipts::updated(&row))
}

async fn handle_transition_roadmap(
    ctx: &ServerCtx,
    args: TransitionRoadmapArgs,
) -> Result<String, ForgeMcpError> {
    let address = ctx.resolver.resolve(args.project_path.as_deref())?;
    let now = ctx.clock.now();
    let to = args.to.status();
    let note = non_empty(args.note);
    let project_key = address.project_key.clone();
    let slug = args.roadmap_slug.clone();
    let (row, from_status) = ctx
        .db
        .call(move |service| {
            let roadmap = service
                .get_roadmap(&project_key, &slug)
                .map_err(|e| ForgeMcpError::from_spec(&e))?
                .ok_or_else(|| unknown_roadmap(&slug))?;
            let from = roadmap.status;
            gate_roadmap_transition(from, to, note.as_deref(), &slug)?;
            let row = service
                .transition_roadmap(
                    &TransitionRoadmapInput {
                        roadmap_id: roadmap.id,
                        to,
                        note: note.clone(),
                        actor: TransitionActor::PluginTool,
                    },
                    now,
                )
                .map_err(|e| ForgeMcpError::from_spec(&e))?;
            Ok((row, objective_status_to_str(from).to_owned()))
        })
        .await?;
    Ok(receipts::transitioned(
        &args.roadmap_slug,
        &from_status,
        &row,
    ))
}

async fn handle_query_roadmap(
    ctx: &ServerCtx,
    args: QueryRoadmapArgs,
) -> Result<String, ForgeMcpError> {
    let address = ctx.resolver.resolve(args.project_path.as_deref())?;
    let with_achievement = args
        .include
        .as_ref()
        .is_some_and(|list| list.contains(&RoadmapInclude::Achievement));
    let project_key = address.project_key.clone();
    let slug = args.slug.clone();
    let (roadmap, milestones, achievement) = ctx
        .db
        .call(move |service| {
            let roadmap = service
                .get_roadmap(&project_key, &slug)
                .map_err(|e| ForgeMcpError::from_spec(&e))?
                .ok_or_else(|| unknown_roadmap(&slug))?;
            let milestones = service
                .list_milestones(&roadmap.id)
                .map_err(|e| ForgeMcpError::from_spec(&e))?;
            let achievement = if with_achievement {
                Some(
                    service
                        .query_roadmap_achievement(&project_key, &slug)
                        .map_err(|e| ForgeMcpError::from_spec(&e))?,
                )
            } else {
                None
            };
            Ok((roadmap, milestones, achievement))
        })
        .await?;
    let mut lines = vec![format!("- milestones: {}", milestones.len())];
    for milestone in &milestones {
        lines.push(format!(
            "  - #{} {} [{}] id={}",
            milestone.seq,
            milestone.title,
            objective_status_to_str(milestone.status),
            milestone.id
        ));
    }
    if let Some(achievement) = &achievement {
        lines.push(format!(
            "- achievement: {}",
            if achievement.completed {
                "completed"
            } else {
                "in progress"
            }
        ));
        for warn in &achievement.warns {
            lines.push(format!("  - warn: zero-carrier AC {}", warn.ac_id));
        }
    }
    Ok(receipts::queried(&roadmap, &lines))
}

async fn handle_list_roadmaps(
    ctx: &ServerCtx,
    args: ListRoadmapArgs,
) -> Result<String, ForgeMcpError> {
    let address = ctx.resolver.resolve(args.project_path.as_deref())?;
    let project_key = address.project_key.clone();
    let rows = ctx
        .db
        .call(move |service| {
            service
                .list_roadmaps(&project_key)
                .map_err(|e| ForgeMcpError::from_spec(&e))
        })
        .await?;
    let mut lines = vec![format!("Roadmap 清单：共 {} 个", rows.len())];
    for row in &rows {
        lines.push(format!(
            "- {} [{}] {}",
            row.slug,
            objective_status_to_str(row.status),
            row.title
        ));
    }
    Ok(lines.join("\n"))
}

fn ac_entries_roadmap(entries: Option<&[AcEntryArg]>) -> Option<Vec<AcEntryInput>> {
    entries.map(|entries| {
        entries
            .iter()
            .map(|entry| AcEntryInput {
                id: entry.id.clone(),
                criterion: entry.criterion.clone(),
                address: None,
            })
            .collect()
    })
}

#[derive(Debug, Clone, Deserialize)]
pub struct AcEntryArg {
    pub criterion: String,
    #[serde(default)]
    pub id: Option<String>,
    #[serde(default)]
    pub address: Option<String>,
}

#[derive(Debug, Clone, Deserialize, JsonSchema)]
pub struct CreateRoadmapArgs {
    #[schemars(description = "Roadmap slug (unique per project).")]
    pub slug: String,
    #[schemars(description = "Roadmap title.")]
    pub title: String,
    #[schemars(with = "String", description = "Optional brief.")]
    #[serde(default)]
    pub brief: Option<String>,
    #[schemars(schema_with = "schema::product_ac_json")]
    #[serde(default)]
    /// 产品级 AC 条目清单。
    pub ac_json: Option<Vec<AcEntryArg>>,
    #[schemars(with = "String", description = "Project root (abs path).")]
    #[serde(default)]
    pub project_path: Option<String>,
}

#[derive(Debug, Clone, Deserialize, JsonSchema)]
pub struct UpdateRoadmapArgs {
    #[schemars(description = "Roadmap slug.")]
    pub slug: String,
    #[schemars(with = "String", description = "New title (optional).")]
    #[serde(default)]
    pub title: Option<String>,
    #[schemars(with = "String", description = "New brief (optional).")]
    #[serde(default)]
    pub brief: Option<String>,
    #[schemars(schema_with = "schema::replacement_ac_json")]
    #[serde(default)]
    /// AC 条目全集（全量替换）。
    pub ac_json: Option<Vec<AcEntryArg>>,
    #[schemars(with = "String", description = "Project root (abs path).")]
    #[serde(default)]
    pub project_path: Option<String>,
}

#[derive(Debug, Clone, Copy, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ObjectiveTarget {
    Pending,
    InProgress,
    AwaitingAcceptance,
    Completed,
}

impl ObjectiveTarget {
    pub(crate) fn status(self) -> ObjectiveStatus {
        match self {
            Self::Pending => ObjectiveStatus::Pending,
            Self::InProgress => ObjectiveStatus::InProgress,
            Self::AwaitingAcceptance => ObjectiveStatus::AwaitingAcceptance,
            Self::Completed => ObjectiveStatus::Completed,
        }
    }
}

#[derive(Debug, Clone, Deserialize, JsonSchema)]
pub struct TransitionRoadmapArgs {
    #[schemars(description = "Roadmap slug.")]
    pub roadmap_slug: String,
    #[schemars(
        with = "String",
        description = "Target status: pending | in_progress | awaiting_acceptance | completed. Human-only edge (awaiting_acceptance→completed) is rejected through the MCP tools."
    )]
    pub to: ObjectiveTarget,
    #[schemars(
        with = "String",
        description = "Transition note; REQUIRED on the return edge (awaiting_acceptance → in_progress) — missing note is rejected."
    )]
    #[serde(default)]
    pub note: Option<String>,
    #[schemars(with = "String", description = "Project root (abs path).")]
    #[serde(default)]
    pub project_path: Option<String>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum RoadmapInclude {
    Achievement,
}

#[derive(Debug, Clone, Deserialize, JsonSchema)]
pub struct QueryRoadmapArgs {
    #[schemars(description = "Roadmap slug.")]
    pub slug: String,
    #[schemars(schema_with = "schema::roadmap_include")]
    #[serde(default)]
    /// include 扩展。
    pub include: Option<Vec<RoadmapInclude>>,
    #[schemars(with = "String", description = "Project root (abs path).")]
    #[serde(default)]
    pub project_path: Option<String>,
}

#[derive(Debug, Clone, Default, Deserialize, JsonSchema)]
pub struct ListRoadmapArgs {
    #[schemars(with = "String", description = "Project root (abs path).")]
    #[serde(default)]
    pub project_path: Option<String>,
}

pub(crate) mod schema {
    fn ac_json(description: &str) -> schemars::Schema {
        rmcp::schemars::json_schema!({
            "type": "array",
            "items": {
                "type": "object",
                "description": description
            },
            "description": description
        })
    }

    pub(crate) fn product_ac_json(_generator: &mut schemars::SchemaGenerator) -> schemars::Schema {
        ac_json(
            "Optional product AC entries: [{criterion, id?}] (ids generated server-side when omitted).",
        )
    }

    pub(crate) fn replacement_ac_json(
        _generator: &mut schemars::SchemaGenerator,
    ) -> schemars::Schema {
        ac_json("Full AC replacement: [{criterion, id?}] (optional).")
    }

    pub(crate) fn roadmap_include(_generator: &mut schemars::SchemaGenerator) -> schemars::Schema {
        rmcp::schemars::json_schema!({
            "type": "array",
            "items": {
                "type": "string",
                "description": "Optional expansions, closed set: achievement. Unknown values are rejected."
            },
            "description": "Optional expansions, closed set: achievement. Unknown values are rejected."
        })
    }
}

mod receipts {
    use super::{ObjectiveStatus, RoadmapRow, objective_status_to_str};
    use crate::tools::receipts as shared_render;

    pub(crate) fn snapshot_lines(roadmap: &RoadmapRow) -> Vec<String> {
        vec![
            format!("- slug: {}", roadmap.slug),
            format!("- title: {}", roadmap.title),
            format!("- status: {}", objective_status_to_str(roadmap.status)),
            format!("- ac: {} entry(ies)", roadmap.ac_json.len()),
        ]
    }

    fn next_step_hint(status: ObjectiveStatus, slug: &str) -> String {
        match status {
            ObjectiveStatus::Pending => {
                format!("创建首个里程碑即自动开工：create_milestone roadmap_slug={slug}")
            }
            ObjectiveStatus::InProgress => {
                "里程碑全部完成后自动转入待验收，或提前送验：transition_roadmap to=awaiting_acceptance"
                    .to_owned()
            }
            ObjectiveStatus::AwaitingAcceptance => {
                "完成需用户决定（human-only）；退回（transition_roadmap to=in_progress）可经工具执行但必须附理由"
                    .to_owned()
            }
            ObjectiveStatus::Completed => "终态：无后续流转".to_owned(),
        }
    }

    fn write_receipt(headline: String, roadmap: &RoadmapRow) -> String {
        let mut lines = vec![headline];
        lines.extend(snapshot_lines(roadmap));
        lines.push(format!(
            "当前阶段：{}",
            shared_render::objective_label(roadmap.status)
        ));
        lines.push(format!(
            "下一步可做：{}",
            next_step_hint(roadmap.status, &roadmap.slug)
        ));
        lines.join("\n")
    }

    pub(crate) fn created(roadmap: &RoadmapRow) -> String {
        write_receipt(
            format!(
                "Roadmap 已创建：{}（{}）",
                roadmap.slug,
                shared_render::objective_label(roadmap.status)
            ),
            roadmap,
        )
    }

    pub(crate) fn updated(roadmap: &RoadmapRow) -> String {
        write_receipt(
            format!(
                "Roadmap 已更新：{}（{}）",
                roadmap.slug,
                shared_render::objective_label(roadmap.status)
            ),
            roadmap,
        )
    }

    pub(crate) fn transitioned(slug: &str, from_status: &str, roadmap: &RoadmapRow) -> String {
        write_receipt(
            format!(
                "Roadmap {slug} 已从「{}」流转到「{}」",
                shared_render::objective_label_by_str(from_status),
                shared_render::objective_label(roadmap.status)
            ),
            roadmap,
        )
    }

    pub(crate) fn queried(roadmap: &RoadmapRow, lines: &[String]) -> String {
        let mut all = vec![format!(
            "✓ 已查询 Roadmap：{}（{}）",
            roadmap.slug,
            shared_render::objective_label(roadmap.status)
        )];
        all.extend(lines.iter().cloned());
        all.join("\n")
    }
}
