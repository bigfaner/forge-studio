//! 左树全树读面（api-usage §3.1）：roadmap → milestone → spec 一次拉齐，
//! 内存组树；折叠与「每批 5 个」归 UI state，读模型只出全量树与固定排序。

use std::collections::HashMap;

use forge_spec::service::AwaitingItem;
use rusqlite::{Connection, params};

use crate::pending;
use crate::studio_read::ac_projection;
use crate::studio_read::types::{MilestoneNode, ProjectTree, ReadError, RoadmapNode, SpecNode};
use crate::studio_read::{
    awaiting_items, map_dispatch, objective_rank, open_bug_counts, spec_rank,
};

pub fn project_tree(conn: &Connection, project_key: &str) -> Result<ProjectTree, ReadError> {
    let roadmaps = load_roadmaps(conn, project_key)?;
    let milestones = load_milestones(conn, project_key)?;
    let mut specs = load_specs(conn, project_key)?;
    specs.sort_by(|a, b| {
        spec_rank(&a.status)
            .cmp(&spec_rank(&b.status))
            .then_with(|| b.created_at.cmp(&a.created_at))
            .then_with(|| b.ord.cmp(&a.ord))
    });
    let ac_totals = spec_ac_totals(conn, project_key, &specs)?;

    let pending_count = pending_count(conn, project_key)?;
    let open_bug_count = open_bug_counts(conn, std::slice::from_ref(&project_key.to_owned()))?
        .get(project_key)
        .copied()
        .unwrap_or(0);
    let bug_total = bug_total(conn, project_key)?;

    let mut by_milestone: HashMap<String, Vec<SpecNode>> = HashMap::new();
    let mut standalone = Vec::new();
    for spec in &specs {
        let node = spec_node(spec, &ac_totals);
        match &spec.milestone_id {
            Some(milestone_id) => {
                by_milestone
                    .entry(milestone_id.clone())
                    .or_default()
                    .push(node);
            }
            None => standalone.push(node),
        }
    }
    let mut nodes = Vec::with_capacity(roadmaps.len());
    for roadmap in &roadmaps {
        let milestones: Vec<MilestoneNode> = milestones
            .iter()
            .filter(|milestone| milestone.roadmap_id == roadmap.id)
            .map(|milestone| {
                let specs = by_milestone.remove(&milestone.id).unwrap_or_default();
                MilestoneNode {
                    id: milestone.id.clone(),
                    seq: milestone.seq,
                    title: milestone.title.clone(),
                    status: milestone.status.clone(),
                    ac_done: specs.iter().map(|spec| spec.ac_done).sum(),
                    ac_total: specs.iter().map(|spec| spec.ac_total).sum(),
                    specs,
                }
            })
            .collect();
        nodes.push(RoadmapNode {
            slug: roadmap.slug.clone(),
            title: roadmap.title.clone(),
            status: roadmap.status.clone(),
            milestones,
        });
    }
    nodes.sort_by(|a, b| {
        objective_rank(&a.status)
            .cmp(&objective_rank(&b.status))
            .then_with(|| a.slug.cmp(&b.slug))
    });
    Ok(ProjectTree {
        pending_count,
        open_bug_count,
        bug_total,
        spec_total: u64::try_from(specs.len()).unwrap_or(u64::MAX),
        roadmaps: nodes,
        standalone_specs: standalone,
    })
}

fn spec_node(
    spec: &SpecMeta,
    ac_totals: &HashMap<String, ac_projection::SpecAcTotals>,
) -> SpecNode {
    let totals = ac_totals.get(&spec.id).cloned().unwrap_or_default();
    SpecNode {
        slug: spec.slug.clone(),
        title: spec.title.clone(),
        status: spec.status.clone(),
        ac_done: totals.met,
        ac_total: totals.total,
    }
}

fn pending_count(conn: &Connection, project_key: &str) -> Result<u64, ReadError> {
    let awaiting = awaiting_items(conn, std::slice::from_ref(&project_key.to_owned()))?;
    let count = pending::pending_decisions(
        conn,
        awaiting
            .get(project_key)
            .map_or(&[] as &[AwaitingItem], Vec::as_slice),
        project_key,
    )
    .map_err(|error| map_dispatch(&error))?
    .len();
    Ok(u64::try_from(count).unwrap_or(u64::MAX))
}

fn bug_total(conn: &Connection, project_key: &str) -> Result<u64, ReadError> {
    let count: i64 = conn.query_row(
        "SELECT COUNT(*) FROM project_bugs WHERE project_key = ?1",
        params![project_key],
        |row| row.get(0),
    )?;
    Ok(u64::try_from(count).unwrap_or(0))
}

struct RoadmapMeta {
    id: String,
    slug: String,
    title: String,
    status: String,
}

struct MilestoneMeta {
    id: String,
    roadmap_id: String,
    seq: i64,
    title: String,
    status: String,
}

struct SpecMeta {
    id: String,
    slug: String,
    title: String,
    status: String,
    milestone_id: Option<String>,
    created_at: String,
    /// 插入序决胜键（rowid）：同刻并列时按写入序稳定，UUID id 无序禁作决胜。
    ord: i64,
}

fn load_roadmaps(conn: &Connection, project_key: &str) -> Result<Vec<RoadmapMeta>, ReadError> {
    let mut statement = conn.prepare(
        "SELECT id, slug, title, roadmap_status FROM spec_roadmaps
         WHERE project_key = ?1 ORDER BY created_at ASC, rowid ASC",
    )?;
    let rows = statement
        .query_map(params![project_key], |row| {
            Ok(RoadmapMeta {
                id: row.get(0)?,
                slug: row.get(1)?,
                title: row.get(2)?,
                status: row.get(3)?,
            })
        })?
        .collect::<Result<Vec<_>, _>>()?;
    Ok(rows)
}

fn load_milestones(conn: &Connection, project_key: &str) -> Result<Vec<MilestoneMeta>, ReadError> {
    let mut statement = conn.prepare(
        "SELECT id, roadmap_id, seq, title, milestone_status FROM spec_milestones
         WHERE roadmap_id IN (SELECT id FROM spec_roadmaps WHERE project_key = ?1)
         ORDER BY roadmap_id ASC, seq ASC",
    )?;
    let rows = statement
        .query_map(params![project_key], |row| {
            Ok(MilestoneMeta {
                id: row.get(0)?,
                roadmap_id: row.get(1)?,
                seq: row.get(2)?,
                title: row.get(3)?,
                status: row.get(4)?,
            })
        })?
        .collect::<Result<Vec<_>, _>>()?;
    Ok(rows)
}

fn load_specs(conn: &Connection, project_key: &str) -> Result<Vec<SpecMeta>, ReadError> {
    let mut statement = conn.prepare(
        "SELECT id, slug, title, spec_status, milestone_id, created_at, rowid FROM spec_specs
         WHERE project_key = ?1",
    )?;
    let rows = statement
        .query_map(params![project_key], |row| {
            Ok(SpecMeta {
                id: row.get(0)?,
                slug: row.get(1)?,
                title: row.get(2)?,
                status: row.get(3)?,
                milestone_id: row.get(4)?,
                created_at: row.get(5)?,
                ord: row.get(6)?,
            })
        })?
        .collect::<Result<Vec<_>, _>>()?;
    Ok(rows)
}

fn spec_ac_totals(
    conn: &Connection,
    project_key: &str,
    specs: &[SpecMeta],
) -> Result<HashMap<String, ac_projection::SpecAcTotals>, ReadError> {
    let spec_ids: Vec<String> = specs.iter().map(|spec| spec.id.clone()).collect();
    let goals = ac_projection::goals_with_acs(conn, &spec_ids)?;
    specs
        .iter()
        .map(|spec| {
            let goals = goals.get(&spec.id).cloned().unwrap_or_default();
            let state = ac_projection::spec_ac_state(conn, project_key, &spec.slug, &goals)?;
            Ok((spec.id.clone(), state.totals))
        })
        .collect()
}
