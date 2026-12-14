use std::path::Path;

use rusqlite::Connection;
use serde::Serialize;

use crate::doc_writer::{assert_doc_rel_path, join_doc_rel_path};
use crate::errors::{SpecError, SpecErrorCode};
use crate::machines::SpecStatus;
use crate::repos::{Repos, objective_status_to_str};

const TRANSITION_TAIL: usize = 10;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RestoreSpec {
    pub slug: String,
    pub title: String,
    pub spec_status: SpecStatus,
    pub tiers: Vec<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct RestoreDoc {
    pub rel_path: String,
    pub content: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct RestoreAc {
    pub criterion: String,
    pub state: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct RestoreGoal {
    pub goal_seq: i64,
    pub title: String,
    pub goal_status: String,
    pub acs: Vec<RestoreAc>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct RestoreTransition {
    pub from: String,
    pub to: String,
    pub actor: String,
    pub note: Option<String>,
    pub created_at: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct RestoreRoadmap {
    pub roadmap_slug: String,
    pub roadmap_status: String,
    pub milestone_id: String,
    pub milestone_seq: i64,
    pub milestone_title: String,
    pub seq_in_roadmap: i64,
    pub milestone_count: i64,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RestoreContext {
    pub spec: RestoreSpec,
    pub doc: Option<RestoreDoc>,
    pub goals: Vec<RestoreGoal>,
    pub transitions: Vec<RestoreTransition>,
    pub roadmap: Option<RestoreRoadmap>,
}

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

// 登记路径读盘前须复验相对路径形态（fail-closed），防库内脏路径越界读文件。
fn restore_doc(
    repos: &Repos<'_>,
    spec_id: &str,
    project_root: &Path,
) -> Result<Option<RestoreDoc>, SpecError> {
    let Some(row) = repos.docs.get_by_spec(spec_id).map_err(|e| db_err(&e))? else {
        return Ok(None);
    };
    assert_doc_rel_path(&row.rel_path)?;
    let content =
        std::fs::read_to_string(join_doc_rel_path(project_root, &row.rel_path)).map_err(|e| {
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

// 挂链里程碑行缺席（外键不变量被外部破坏时）按未挂链返回 None。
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
