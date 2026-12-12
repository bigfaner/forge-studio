//! restore_context 装配：一次取回在某规格上继续工作所需的上下文（只读）。
//!
//! 读规格行 + 目标判据 + 文档登记与正文 + 最近 10 条流转 + 所属路线图与里程碑位置。

use std::path::Path;

use rusqlite::Connection;
use serde::Serialize;

use crate::doc_writer::assert_doc_rel_path;
use crate::errors::{SpecError, SpecErrorCode};
use crate::machines::SpecStatus;
use crate::repos::{Repos, objective_status_to_str};

/// 流转台账条数上限（最近 10 条，架构裁决 7）。
const TRANSITION_TAIL: usize = 10;

/// 规格摘要块（spec 块由协议适配层拼装，状态拼写经 `spec_status_to_str`）。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RestoreSpec {
    /// 规格逻辑键。
    pub slug: String,
    /// 标题。
    pub title: String,
    /// 状态现值。
    pub spec_status: SpecStatus,
    /// 交付档位（归一后的六值词表串）。
    pub tiers: Vec<String>,
}

/// 文档块：登记行相对路径与正文全文。
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct RestoreDoc {
    /// 相对项目根路径。
    pub rel_path: String,
    /// 文档正文全文。
    pub content: String,
}

/// 单条判据及其状态。
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct RestoreAc {
    /// 判据原文（逐字精确）。
    pub criterion: String,
    /// 判据状态（随所属 Goal 的终审状态投影）。
    pub state: String,
}

/// 单目标及其判据。
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct RestoreGoal {
    /// 呈现序（1 起）。
    pub goal_seq: i64,
    /// Goal 标题。
    pub title: String,
    /// Goal 终审状态。
    pub goal_status: String,
    /// 判据清单（sort_key 序）。
    pub acs: Vec<RestoreAc>,
}

/// 单条流转台账行。
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct RestoreTransition {
    /// 流转源态。
    pub from: String,
    /// 流转目标态。
    pub to: String,
    /// 操作者通道。
    pub actor: String,
    /// 理由留痕（可空）。
    pub note: Option<String>,
    /// 流转时间。
    pub created_at: String,
}

/// 所属路线图与里程碑位置；未挂链时整块为 `None`。
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct RestoreRoadmap {
    /// 路线图逻辑键。
    pub roadmap_slug: String,
    /// 路线图状态现值（库内拼写）。
    pub roadmap_status: String,
    /// 挂链里程碑行 id。
    pub milestone_id: String,
    /// 里程碑推进序。
    pub milestone_seq: i64,
    /// 里程碑标题。
    pub milestone_title: String,
    /// 里程碑在路线图内的位置（= 推进序）。
    pub seq_in_roadmap: i64,
    /// 路线图下里程碑总数。
    pub milestone_count: i64,
}

/// restore_context 装配结果（spec 块不序列化，由协议适配层拼装）。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RestoreContext {
    /// 规格摘要。
    pub spec: RestoreSpec,
    /// 文档块；未登记时 `None`。
    pub doc: Option<RestoreDoc>,
    /// 目标判据（sort_key 序）。
    pub goals: Vec<RestoreGoal>,
    /// 最近 10 条流转（created_at 序）。
    pub transitions: Vec<RestoreTransition>,
    /// 所属路线图与里程碑位置；未挂链时 `None`。
    pub roadmap: Option<RestoreRoadmap>,
}

/// restore_context 装配单源：spec 缺席返回 `Ok(None)`（上层映射 `ERR_SPEC_NOT_FOUND`）。
///
/// # Errors
/// SQL 失败或登记文档读盘失败上抛。
pub fn restore_context(
    conn: &Connection,
    project_key: &str,
    slug: &str,
    project_root: &Path,
) -> Result<Option<RestoreContext>, SpecError> {
    let repos = Repos::new(conn);
    let Some(spec) = repos
        .specs
        .get_by_slug(project_key, slug)
        .map_err(|e| db_err(&e))?
    else {
        return Ok(None);
    };
    let goals = restore_goals(&repos, &spec.id)?;
    let doc = restore_doc(&repos, &spec.id, project_root)?;
    let transitions = restore_transitions(&repos, &spec.id)?;
    let roadmap = restore_roadmap(&repos, spec.milestone_id.as_deref())?;
    Ok(Some(RestoreContext {
        spec: RestoreSpec {
            slug: spec.slug,
            title: spec.title,
            spec_status: spec.status,
            tiers: spec.tiers,
        },
        doc,
        goals,
        transitions,
        roadmap,
    }))
}

/// 目标判据装配：判据状态随所属 Goal 的终审状态投影。
fn restore_goals(repos: &Repos<'_>, spec_id: &str) -> Result<Vec<RestoreGoal>, SpecError> {
    let mut goals = Vec::new();
    for goal in repos
        .specs
        .list_goals_by_spec(spec_id)
        .map_err(|e| db_err(&e))?
    {
        let acs = repos
            .specs
            .list_acs_by_goal(&goal.id)
            .map_err(|e| db_err(&e))?
            .into_iter()
            .map(|ac| RestoreAc {
                criterion: ac.criterion,
                state: goal.goal_status.clone(),
            })
            .collect();
        goals.push(RestoreGoal {
            goal_seq: goal.sort_key,
            title: goal.title,
            goal_status: goal.goal_status,
            acs,
        });
    }
    Ok(goals)
}

/// 文档装配：登记缺席返回 `None`；登记路径先复验形状（fail-closed），合规才读正文
/// （读盘失败 fail-closed 上抛）。
fn restore_doc(
    repos: &Repos<'_>,
    spec_id: &str,
    project_root: &Path,
) -> Result<Option<RestoreDoc>, SpecError> {
    let Some(row) = repos.docs.get_by_spec(spec_id).map_err(|e| db_err(&e))? else {
        return Ok(None);
    };
    assert_doc_rel_path(&row.rel_path)?;
    let content = std::fs::read_to_string(project_root.join(&row.rel_path)).map_err(|e| {
        SpecError::new(
            SpecErrorCode::DocWrite,
            format!("Spec 文档读盘失败：rel_path={} {e}", row.rel_path),
        )
    })?;
    Ok(Some(RestoreDoc {
        rel_path: row.rel_path,
        content,
    }))
}

/// 流转装配：台账尾帧最近 10 条（保持 created_at 序）。
fn restore_transitions(
    repos: &Repos<'_>,
    spec_id: &str,
) -> Result<Vec<RestoreTransition>, SpecError> {
    let rows = repos
        .transitions
        .list_by_spec(spec_id)
        .map_err(|e| db_err(&e))?;
    let tail_start = rows.len().saturating_sub(TRANSITION_TAIL);
    Ok(rows[tail_start..]
        .iter()
        .map(|row| RestoreTransition {
            from: row.from_status.clone(),
            to: row.to_status.clone(),
            actor: row.actor.clone(),
            note: row.note.clone(),
            created_at: row.created_at.clone(),
        })
        .collect())
}

/// 路线图位置装配：未挂链返回 `None`；挂链行缺席（守卫不变量被破坏）同视为未挂链。
fn restore_roadmap(
    repos: &Repos<'_>,
    milestone_id: Option<&str>,
) -> Result<Option<RestoreRoadmap>, SpecError> {
    let Some(milestone_id) = milestone_id else {
        return Ok(None);
    };
    let Some(milestone) = repos
        .milestones
        .find_by_id(milestone_id)
        .map_err(|e| db_err(&e))?
    else {
        return Ok(None);
    };
    let milestone_count = repos
        .milestones
        .list_by_roadmap(&milestone.roadmap_id)
        .map_err(|e| db_err(&e))?
        .len();
    let Ok(count) = i64::try_from(milestone_count) else {
        return Err(SpecError::new(
            SpecErrorCode::DbWrite,
            format!("里程碑总数越界：{milestone_count}"),
        ));
    };
    Ok(repos
        .roadmaps
        .find_by_id(&milestone.roadmap_id)
        .map_err(|e| db_err(&e))?
        .map(|roadmap| RestoreRoadmap {
            roadmap_slug: roadmap.slug,
            roadmap_status: objective_status_to_str(roadmap.status).to_owned(),
            milestone_id: milestone.id.clone(),
            milestone_seq: milestone.seq,
            milestone_title: milestone.title.clone(),
            seq_in_roadmap: milestone.seq,
            milestone_count: count,
        }))
}

fn db_err(e: &rusqlite::Error) -> SpecError {
    SpecError::new(SpecErrorCode::DbWrite, e.to_string())
}
