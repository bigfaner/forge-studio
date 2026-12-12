//! 里程碑六工具：create_milestone / update_milestone / move_milestone /
//! transition_milestone / query_milestone / list_milestones。名字与参数同 dsh
//! 内置工具，每工具另收可选 `project_path`；里程碑流转先过本 crate 的 objective
//! 策略门再放行核心服务。

use forge_spec::machines::ObjectiveStatus;
use forge_spec::milestone::{
    AcEntryInput, CreateMilestoneInput, MoveMilestoneInput, TransitionMilestoneInput,
    UpdateMilestoneInput,
};
use forge_spec::repos::{MilestoneRow, objective_status_to_str};
use forge_spec::specs::TransitionActor;
use rmcp::handler::server::router::tool::ToolRoute;
use rmcp::schemars::JsonSchema;
use serde::Deserialize;
use serde_json::json;

use crate::errors::ForgeMcpError;
use crate::server::{ForgeServer, ServerCtx};
use crate::tools::receipts as shared_render;
use crate::tools::roadmap_tools::{AcEntryArg, ObjectiveTarget};
use crate::tools::spec_tools::{ctx_route, dyn_tool_route, non_empty};
use crate::tools::{gate_milestone_transition, unknown_roadmap};

pub(crate) fn milestone_tool_routes() -> Result<Vec<ToolRoute<ForgeServer>>, ForgeMcpError> {
    Ok(vec![
        route_create_milestone()?,
        route_update_milestone()?,
        route_move_milestone()?,
        route_transition_milestone()?,
        route_query_milestone()?,
        route_list_milestones()?,
    ])
}

/// 里程碑六工具的注册名清单（顺序 = 注册序）。
pub const MILESTONE_TOOL_NAMES: [&str; 6] = [
    "create_milestone",
    "update_milestone",
    "move_milestone",
    "transition_milestone",
    "query_milestone",
    "list_milestones",
];

fn route_create_milestone() -> Result<ToolRoute<ForgeServer>, ForgeMcpError> {
    dyn_tool_route::<CreateMilestoneArgs>(
        "create_milestone",
        "Create a milestone under a roadmap: seq is assigned server-side (returned in the snapshot — address it by milestone_id afterwards). Module AC entries (ac_json) may point back to roadmap AC entry ids via address. The first milestone starts in_progress immediately.",
        ctx_route!(handle_create_milestone),
    )
}

fn route_update_milestone() -> Result<ToolRoute<ForgeServer>, ForgeMcpError> {
    dyn_tool_route::<UpdateMilestoneArgs>(
        "update_milestone",
        "Update milestone fields (title / brief / ac_json full replacement; address validation same gate as create). Path resolution = roadmap_slug + milestone_id.",
        ctx_route!(handle_update_milestone),
    )
}

fn route_move_milestone() -> Result<ToolRoute<ForgeServer>, ForgeMcpError> {
    dyn_tool_route::<MoveMilestoneArgs>(
        "move_milestone",
        "Move a milestone to a relative position: give exactly one of before / after (a sibling milestone_id) — everything else shifts automatically. Full new order is returned (zero re-query).",
        ctx_route!(handle_move_milestone),
    )
}

fn route_transition_milestone() -> Result<ToolRoute<ForgeServer>, ForgeMcpError> {
    dyn_tool_route::<TransitionMilestoneArgs>(
        "transition_milestone",
        "Transition a milestone along its state machine (legal edges: pending→in_progress, in_progress→awaiting_acceptance, awaiting_acceptance→completed (human-only), awaiting_acceptance→in_progress (note required)). awaiting_acceptance→completed is human-only — it is rejected through the MCP tools; carry it out only after an explicit user decision made outside this channel. The return edge (awaiting_acceptance → in_progress) requires a note. Chain edges (next milestone start / roadmap awaiting_acceptance) fire atomically in the same transaction. The transition is written atomically with its ledger entry; the actor is fixed to the conversation tool channel.",
        ctx_route!(handle_transition_milestone),
    )
}

fn route_query_milestone() -> Result<ToolRoute<ForgeServer>, ForgeMcpError> {
    dyn_tool_route::<QueryMilestoneArgs>(
        "query_milestone",
        "Query one milestone: snapshot (milestoneId always carried). include=['specs'] adds the linked spec cards (slug/status/goalCount); include=['achievement'] adds the derived achievement (all linked specs completed?).",
        ctx_route!(handle_query_milestone),
    )
}

fn route_list_milestones() -> Result<ToolRoute<ForgeServer>, ForgeMcpError> {
    dyn_tool_route::<ListMilestonesArgs>(
        "list_milestones",
        "List milestones of a roadmap (seq order; ids always carried). Read-only.",
        ctx_route!(handle_list_milestones),
    )
}

/// 里程碑缺席的结构化错误（`ERR_SPEC_MILESTONE_UNKNOWN`）。
fn unknown_milestone(milestone_id: &str) -> ForgeMcpError {
    ForgeMcpError::spec_with(
        "ERR_SPEC_MILESTONE_UNKNOWN",
        format!("milestone 缺席：{milestone_id}"),
        json!({ "entity": "milestone", "milestone_id": milestone_id }),
    )
}

async fn handle_create_milestone(
    ctx: &ServerCtx,
    args: CreateMilestoneArgs,
) -> Result<String, ForgeMcpError> {
    let address = ctx.resolver.resolve(args.project_path.as_deref())?;
    let now = ctx.clock.now();
    let project_key = address.project_key.clone();
    let roadmap_slug = args.roadmap_slug.clone();
    let input = CreateMilestoneInput {
        roadmap_id: String::new(),
        title: args.title.clone(),
        brief: non_empty(args.brief.clone()),
        ac_entries: ac_entries_milestone(args.ac_json.as_deref()),
    };
    let row = ctx
        .db
        .call(move |service| {
            let roadmap = service
                .get_roadmap(&project_key, &roadmap_slug)
                .map_err(|e| ForgeMcpError::from_spec(&e))?
                .ok_or_else(|| unknown_roadmap(&roadmap_slug))?;
            let input = CreateMilestoneInput {
                roadmap_id: roadmap.id,
                ..input
            };
            service
                .create_milestone(&input, now)
                .map_err(|e| ForgeMcpError::from_spec(&e))
        })
        .await?;
    Ok(receipts::created(&row))
}

async fn handle_update_milestone(
    ctx: &ServerCtx,
    args: UpdateMilestoneArgs,
) -> Result<String, ForgeMcpError> {
    let address = ctx.resolver.resolve(args.project_path.as_deref())?;
    let now = ctx.clock.now();
    let project_key = address.project_key.clone();
    let roadmap_slug = args.roadmap_slug.clone();
    let input = UpdateMilestoneInput {
        milestone_id: args.milestone_id.clone(),
        title: non_empty(args.title.clone()),
        brief: non_empty(args.brief.clone()),
        ac_entries: ac_entries_milestone(args.ac_json.as_deref()),
    };
    let row = ctx
        .db
        .call(move |service| {
            require_milestone_in_roadmap(
                service,
                &project_key,
                &roadmap_slug,
                &input.milestone_id,
            )?;
            service
                .update_milestone(&input, now)
                .map_err(|e| ForgeMcpError::from_spec(&e))
        })
        .await?;
    Ok(receipts::updated(&row))
}

async fn handle_move_milestone(
    ctx: &ServerCtx,
    args: MoveMilestoneArgs,
) -> Result<String, ForgeMcpError> {
    let anchor_kind = usize::from(args.before.is_some()) + usize::from(args.after.is_some());
    if anchor_kind != 1 {
        return Err(ForgeMcpError::args_invalid(
            "move_milestone: exactly one of before / after is required",
        ));
    }
    let address = ctx.resolver.resolve(args.project_path.as_deref())?;
    let now = ctx.clock.now();
    let project_key = address.project_key.clone();
    let roadmap_slug = args.roadmap_slug.clone();
    let input = MoveMilestoneInput {
        roadmap_id: String::new(),
        milestone_id: args.milestone_id.clone(),
        before: non_empty(args.before.clone()),
        after: non_empty(args.after.clone()),
    };
    let result = ctx
        .db
        .call(move |service| {
            let roadmap = service
                .get_roadmap(&project_key, &roadmap_slug)
                .map_err(|e| ForgeMcpError::from_spec(&e))?
                .ok_or_else(|| unknown_roadmap(&roadmap_slug))?;
            let input = MoveMilestoneInput {
                roadmap_id: roadmap.id,
                ..input
            };
            service
                .move_milestone(&input, now)
                .map_err(|e| ForgeMcpError::from_spec(&e))
        })
        .await?;
    let mut lines = vec![format!(
        "Milestone 已移动（Roadmap 内共 {} 个）",
        result.assignments.len()
    )];
    for (id, seq) in &result.assignments {
        lines.push(format!("- #{seq} {id}"));
    }
    Ok(lines.join("\n"))
}

async fn handle_transition_milestone(
    ctx: &ServerCtx,
    args: TransitionMilestoneArgs,
) -> Result<String, ForgeMcpError> {
    let address = ctx.resolver.resolve(args.project_path.as_deref())?;
    let now = ctx.clock.now();
    let to = args.to.status();
    let note = non_empty(args.note.clone());
    let project_key = address.project_key.clone();
    let roadmap_slug = args.roadmap_slug.clone();
    let milestone_id = args.milestone_id.clone();
    let (row, from_status, chain_writes) = ctx
        .db
        .call(move |service| {
            let milestone =
                require_milestone_in_roadmap(service, &project_key, &roadmap_slug, &milestone_id)?;
            let from = milestone.status;
            gate_milestone_transition(from, to, note.as_deref(), &milestone_id)?;
            let (row, writes) = service
                .transition_milestone(
                    &TransitionMilestoneInput {
                        milestone_id: milestone.id,
                        to,
                        note: note.clone(),
                        actor: TransitionActor::PluginTool,
                    },
                    now,
                )
                .map_err(|e| ForgeMcpError::from_spec(&e))?;
            Ok((row, objective_status_to_str(from).to_owned(), writes.len()))
        })
        .await?;
    Ok(receipts::transitioned(
        &args.milestone_id,
        &from_status,
        &row,
        chain_writes,
    ))
}

async fn handle_query_milestone(
    ctx: &ServerCtx,
    args: QueryMilestoneArgs,
) -> Result<String, ForgeMcpError> {
    let address = ctx.resolver.resolve(args.project_path.as_deref())?;
    let with_specs = args
        .include
        .as_ref()
        .is_some_and(|list| list.contains(&MilestoneInclude::Specs));
    let with_achievement = args
        .include
        .as_ref()
        .is_some_and(|list| list.contains(&MilestoneInclude::Achievement));
    let project_key = address.project_key.clone();
    let roadmap_slug = args.roadmap_slug.clone();
    let milestone_id = args.milestone_id.clone();
    let (milestone, specs) = ctx
        .db
        .call(move |service| {
            let milestone =
                require_milestone_in_roadmap(service, &project_key, &roadmap_slug, &milestone_id)?;
            let specs = if with_specs || with_achievement {
                Some(
                    service
                        .list_milestone_specs(&milestone.id)
                        .map_err(|e| ForgeMcpError::from_spec(&e))?,
                )
            } else {
                None
            };
            Ok((milestone, specs))
        })
        .await?;
    let mut lines = receipts::snapshot_lines(&milestone);
    if let Some(specs) = &specs {
        for spec in specs {
            lines.push(format!(
                "- spec: {} [{}]",
                spec.slug,
                forge_spec::repos::spec_status_to_str(spec.status)
            ));
        }
    }
    if with_achievement {
        let completed = specs.as_ref().is_some_and(|specs| {
            !specs.is_empty()
                && specs
                    .iter()
                    .all(|s| forge_spec::repos::spec_status_to_str(s.status) == "completed")
        });
        lines.push(format!(
            "- achievement: {}",
            if completed {
                "completed"
            } else {
                "in progress"
            }
        ));
    }
    let mut all = vec![format!(
        "✓ 已查询 Milestone：#{} {}（{}）",
        milestone.seq,
        milestone.title,
        shared_render::objective_label(milestone.status)
    )];
    all.extend(lines);
    Ok(all.join("\n"))
}

async fn handle_list_milestones(
    ctx: &ServerCtx,
    args: ListMilestonesArgs,
) -> Result<String, ForgeMcpError> {
    let address = ctx.resolver.resolve(args.project_path.as_deref())?;
    let project_key = address.project_key.clone();
    let roadmap_slug = args.roadmap_slug.clone();
    let rows = ctx
        .db
        .call(move |service| {
            let roadmap = service
                .get_roadmap(&project_key, &roadmap_slug)
                .map_err(|e| ForgeMcpError::from_spec(&e))?
                .ok_or_else(|| unknown_roadmap(&roadmap_slug))?;
            service
                .list_milestones(&roadmap.id)
                .map_err(|e| ForgeMcpError::from_spec(&e))
        })
        .await?;
    let mut lines = vec![format!("Milestone 清单：共 {} 个", rows.len())];
    for row in &rows {
        lines.push(format!(
            "- #{} {} [{}] id={}",
            row.seq,
            row.title,
            objective_status_to_str(row.status),
            row.id
        ));
    }
    Ok(lines.join("\n"))
}

/// 寻径 + 归属校验单点：milestone 必须存在且属于 roadmap_slug 指向的 roadmap。
fn require_milestone_in_roadmap(
    service: &forge_spec::service::SpecService,
    project_key: &str,
    roadmap_slug: &str,
    milestone_id: &str,
) -> Result<MilestoneRow, ForgeMcpError> {
    let roadmap = service
        .get_roadmap(project_key, roadmap_slug)
        .map_err(|e| ForgeMcpError::from_spec(&e))?
        .ok_or_else(|| unknown_roadmap(roadmap_slug))?;
    let milestone = service
        .find_milestone(milestone_id)
        .map_err(|e| ForgeMcpError::from_spec(&e))?
        .ok_or_else(|| unknown_milestone(milestone_id))?;
    if milestone.roadmap_id != roadmap.id {
        return Err(unknown_milestone(milestone_id));
    }
    Ok(milestone)
}

/// AC 入参 → milestone 侧服务入参（address 保留，缺席指向由服务层校验拒绝）。
fn ac_entries_milestone(entries: Option<&[AcEntryArg]>) -> Option<Vec<AcEntryInput>> {
    entries.map(|entries| {
        entries
            .iter()
            .map(|entry| AcEntryInput {
                id: entry.id.clone(),
                criterion: entry.criterion.clone(),
                address: entry.address.clone(),
            })
            .collect()
    })
}

// ── 入参结构体（serde 派生 + schemars 派生 inputSchema，字段逐项对齐 dsh schema）──

/// create_milestone 入参。
#[derive(Debug, Clone, Deserialize, JsonSchema)]
pub struct CreateMilestoneArgs {
    /// 父 roadmap slug。
    #[schemars(description = "Parent roadmap slug.")]
    pub roadmap_slug: String,
    /// 标题。
    #[schemars(description = "Milestone title.")]
    pub title: String,
    /// 简报。
    #[schemars(with = "String", description = "Optional brief.")]
    #[serde(default)]
    pub brief: Option<String>,
    #[schemars(schema_with = "schema::module_ac_json")]
    #[serde(default)]
    /// 模块级 AC 条目清单。
    pub ac_json: Option<Vec<AcEntryArg>>,
    /// 项目检出根。
    #[schemars(
        with = "String",
        description = "Optional project root (absolute path). Defaults to the server process working directory."
    )]
    #[serde(default)]
    pub project_path: Option<String>,
}

/// update_milestone 入参。
#[derive(Debug, Clone, Deserialize, JsonSchema)]
pub struct UpdateMilestoneArgs {
    /// 父 roadmap slug。
    #[schemars(description = "Parent roadmap slug.")]
    pub roadmap_slug: String,
    /// Milestone 行 id。
    #[schemars(description = "Milestone id (UUID anchor — stable across reordering/renames).")]
    pub milestone_id: String,
    /// 新标题。
    #[schemars(with = "String", description = "New title (optional).")]
    #[serde(default)]
    pub title: Option<String>,
    /// 新简报。
    #[schemars(with = "String", description = "New brief (optional).")]
    #[serde(default)]
    pub brief: Option<String>,
    #[schemars(schema_with = "schema::module_replacement_ac_json")]
    #[serde(default)]
    /// AC 条目全集（全量替换）。
    pub ac_json: Option<Vec<AcEntryArg>>,
    /// 项目检出根。
    #[schemars(
        with = "String",
        description = "Optional project root (absolute path). Defaults to the server process working directory."
    )]
    #[serde(default)]
    pub project_path: Option<String>,
}

/// move_milestone 入参（before / after 恰给其一）。
#[derive(Debug, Clone, Deserialize, JsonSchema)]
pub struct MoveMilestoneArgs {
    /// 父 roadmap slug。
    #[schemars(description = "Parent roadmap slug.")]
    pub roadmap_slug: String,
    /// 待移动里程碑。
    #[schemars(description = "Milestone to move.")]
    pub milestone_id: String,
    /// 前锚。
    #[schemars(
        with = "String",
        description = "Insert before this milestone_id (mutually exclusive with after)."
    )]
    #[serde(default)]
    pub before: Option<String>,
    /// 后锚。
    #[schemars(
        with = "String",
        description = "Insert after this milestone_id (mutually exclusive with before)."
    )]
    #[serde(default)]
    pub after: Option<String>,
    /// 项目检出根。
    #[schemars(
        with = "String",
        description = "Optional project root (absolute path). Defaults to the server process working directory."
    )]
    #[serde(default)]
    pub project_path: Option<String>,
}

/// transition_milestone 入参。
#[derive(Debug, Clone, Deserialize, JsonSchema)]
pub struct TransitionMilestoneArgs {
    /// 父 roadmap slug。
    #[schemars(description = "Parent roadmap slug.")]
    pub roadmap_slug: String,
    /// Milestone 行 id。
    #[schemars(description = "Milestone id.")]
    pub milestone_id: String,
    /// 目标态。
    #[schemars(
        with = "String",
        description = "Target status: pending | in_progress | awaiting_acceptance | completed. Human-only edge (awaiting_acceptance→completed) is rejected through the MCP tools."
    )]
    pub to: ObjectiveTarget,
    /// 流转理由。
    #[schemars(
        with = "String",
        description = "Transition note; REQUIRED on the return edge (awaiting_acceptance → in_progress) — missing note is rejected."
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

/// query_milestone include 封闭集。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum MilestoneInclude {
    /// 挂链规格卡。
    Specs,
    /// 达成派生。
    Achievement,
}

/// query_milestone 入参。
#[derive(Debug, Clone, Deserialize, JsonSchema)]
pub struct QueryMilestoneArgs {
    /// 父 roadmap slug。
    #[schemars(description = "Parent roadmap slug.")]
    pub roadmap_slug: String,
    /// Milestone 行 id。
    #[schemars(description = "Milestone id.")]
    pub milestone_id: String,
    #[schemars(schema_with = "schema::milestone_include")]
    #[serde(default)]
    /// include 扩展。
    pub include: Option<Vec<MilestoneInclude>>,
    /// 项目检出根。
    #[schemars(
        with = "String",
        description = "Optional project root (absolute path). Defaults to the server process working directory."
    )]
    #[serde(default)]
    pub project_path: Option<String>,
}

/// list_milestones 入参。
#[derive(Debug, Clone, Deserialize, JsonSchema)]
pub struct ListMilestonesArgs {
    /// 父 roadmap slug。
    #[schemars(description = "Parent roadmap slug.")]
    pub roadmap_slug: String,
    /// 项目检出根。
    #[schemars(
        with = "String",
        description = "Optional project root (absolute path). Defaults to the server process working directory."
    )]
    #[serde(default)]
    pub project_path: Option<String>,
}

/// 手写 schema 片段（对齐 dsh 的形状与描述）。
mod schema {
    /// ac_json（模块级）。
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

    /// create_milestone 的 ac_json。
    pub(crate) fn module_ac_json(_generator: &mut schemars::SchemaGenerator) -> schemars::Schema {
        ac_json(
            "Optional module AC entries: [{criterion, address?, id?}] (address = roadmap AC entry id).",
        )
    }

    /// update_milestone 的 ac_json。
    pub(crate) fn module_replacement_ac_json(
        _generator: &mut schemars::SchemaGenerator,
    ) -> schemars::Schema {
        ac_json("Full AC replacement: [{criterion, address?, id?}] (optional).")
    }

    /// query_milestone 的 include。
    pub(crate) fn milestone_include(
        _generator: &mut schemars::SchemaGenerator,
    ) -> schemars::Schema {
        rmcp::schemars::json_schema!({
            "type": "array",
            "items": {
                "type": "string",
                "description": "Optional expansions, closed set: specs | achievement. Unknown values are rejected."
            },
            "description": "Optional expansions, closed set: specs | achievement. Unknown values are rejected."
        })
    }
}

/// milestone 回执拼装（写工具尾两行 + 读工具键值行）。
mod receipts {
    use super::{MilestoneRow, ObjectiveStatus, objective_status_to_str};
    use crate::tools::receipts as shared_render;

    /// milestone 快照键值行（id/seq 恒携带）。
    pub(crate) fn snapshot_lines(milestone: &MilestoneRow) -> Vec<String> {
        vec![
            format!("- id: {}", milestone.id),
            format!("- seq: {}", milestone.seq),
            format!("- title: {}", milestone.title),
            format!("- status: {}", objective_status_to_str(milestone.status)),
            format!("- ac: {} entry(ies)", milestone.ac_json.len()),
        ]
    }

    /// 下一步指引（四态）。
    fn next_step_hint(status: ObjectiveStatus) -> String {
        match status {
            ObjectiveStatus::Pending => "前序里程碑完成后按序自动开工".to_owned(),
            ObjectiveStatus::InProgress => {
                "实现完成后送验收：transition_milestone to=awaiting_acceptance".to_owned()
            }
            ObjectiveStatus::AwaitingAcceptance => {
                "完成需用户决定（human-only）；退回（transition_milestone to=in_progress）可经工具执行但必须附理由"
                    .to_owned()
            }
            ObjectiveStatus::Completed => "终态：无后续流转".to_owned(),
        }
    }

    fn write_receipt(headline: String, milestone: &MilestoneRow) -> String {
        let mut lines = vec![headline];
        lines.extend(snapshot_lines(milestone));
        lines.push(format!(
            "当前阶段：{}",
            shared_render::objective_label(milestone.status)
        ));
        lines.push(format!("下一步可做：{}", next_step_hint(milestone.status)));
        lines.join("\n")
    }

    /// create_milestone 回执。
    pub(crate) fn created(milestone: &MilestoneRow) -> String {
        write_receipt(
            format!(
                "Milestone 已创建：#{} {}（{}）",
                milestone.seq,
                milestone.title,
                shared_render::objective_label(milestone.status)
            ),
            milestone,
        )
    }

    /// update_milestone 回执。
    pub(crate) fn updated(milestone: &MilestoneRow) -> String {
        write_receipt(
            format!(
                "Milestone 已更新：#{} {}（{}）",
                milestone.seq,
                milestone.title,
                shared_render::objective_label(milestone.status)
            ),
            milestone,
        )
    }

    /// transition_milestone 回执（首行带流转前状态，链写非空时附计数行）。
    pub(crate) fn transitioned(
        milestone_id: &str,
        from_status: &str,
        milestone: &MilestoneRow,
        chain_writes: usize,
    ) -> String {
        let mut receipt = write_receipt(
            format!(
                "Milestone {milestone_id} 已从「{}」流转到「{}」",
                shared_render::objective_label_by_str(from_status),
                shared_render::objective_label(milestone.status)
            ),
            milestone,
        );
        if chain_writes > 0 {
            receipt = format!("{receipt}\n- chain writes: {chain_writes}");
        }
        receipt
    }
}
