//! Roadmap 透视（api-usage §4.1）：roadmap + product AC + 里程碑模块 AC +
//! 全 spec 行 + 容器任务 + 流转史，常量条数查询；连线边由 UI 从同一返回体组装。

use std::collections::HashMap;

use rusqlite::{Connection, params};

use crate::studio_read::ac_projection::{self, SpecAcState};
use crate::studio_read::types::{
    AcNode, MilestoneXray, ModuleAc, ReadError, RoadmapHead, RoadmapXray, SpecXray, TaskXray,
    XrayCounts,
};
use crate::studio_read::{invalid_value, roadmap_history, spec_rank, task_rank};
use forge_spec::repos::AcEntry;

pub fn roadmap_xray(conn: &Connection, roadmap_slug: &str) -> Result<RoadmapXray, ReadError> {
    let roadmap = load_roadmap(conn, roadmap_slug)?;
    let milestones = load_milestones(conn, &roadmap.id)?;
    let specs = load_roadmap_specs(conn, &roadmap.id)?;
    let tasks_by_slug =
        ac_projection::load_tasks_for_slugs(conn, &roadmap.project_key, &spec_slugs(&specs))?;
    let goals_by_spec = ac_projection::goals_with_acs(conn, &spec_ids(&specs))?;
    let mut states: HashMap<String, SpecAcState> = HashMap::new();
    for (spec_id, meta) in &specs {
        let goals = goals_by_spec.get(spec_id).map_or(&[][..], Vec::as_slice);
        let tasks = tasks_by_slug.get(&meta.slug).cloned().unwrap_or_default();
        let state = ac_projection::spec_ac_state_from_tasks(tasks, goals);
        states.insert(meta.slug.clone(), state);
    }

    let product_acs = ac_nodes(&roadmap.ac_entries, &specs, &states);
    let milestones_out = milestones
        .iter()
        .map(|milestone| milestone_xray(milestone, &specs, &states))
        .collect::<Vec<_>>();

    let mut specs_out: Vec<SpecXray> = specs
        .iter()
        .map(|(_, meta)| {
            let state = states.get(&meta.slug).cloned().unwrap_or_default();
            SpecXray {
                slug: meta.slug.clone(),
                title: meta.title.clone(),
                status: meta.status.clone(),
                milestone_id: meta.milestone_id.clone(),
                acs: state
                    .acs
                    .iter()
                    .map(|ac| AcNode {
                        id: ac.id.clone(),
                        text: ac.criterion.clone(),
                        met: ac.met,
                    })
                    .collect(),
            }
        })
        .collect();
    specs_out.sort_by_key(|spec| spec_rank(&spec.status));

    let mut tasks: Vec<TaskXray> = specs
        .iter()
        .flat_map(|(_, meta)| {
            let spec_acs = states
                .get(&meta.slug)
                .map_or_else(Vec::new, |state| state.acs.clone());
            tasks_by_slug
                .get(&meta.slug)
                .into_iter()
                .flatten()
                .map(move |task| TaskXray {
                    slug: meta.slug.clone(),
                    local_id: task.local_id.clone(),
                    title: task.title.clone(),
                    status: task.status.clone(),
                    expert: task.expert.clone(),
                    ac_ids: ac_projection::task_aligned_ac_ids(&spec_acs, task),
                })
        })
        .collect();
    tasks.sort_by(|a, b| {
        task_rank(&a.status)
            .cmp(&task_rank(&b.status))
            .then_with(|| a.slug.cmp(&b.slug))
            .then_with(|| a.local_id.cmp(&b.local_id))
    });
    let tasks_total = u64::try_from(tasks.len()).unwrap_or(u64::MAX);

    Ok(RoadmapXray {
        roadmap: RoadmapHead {
            slug: roadmap.slug.clone(),
            title: roadmap.title.clone(),
            brief: roadmap.brief.clone(),
            status: roadmap.status.clone(),
            product_acs,
        },
        milestones: milestones_out,
        specs: specs_out,
        tasks,
        counts: XrayCounts {
            product_acs: u64::try_from(roadmap.ac_entries.len()).unwrap_or(u64::MAX),
            milestones: u64::try_from(milestones.len()).unwrap_or(u64::MAX),
            specs: u64::try_from(specs.len()).unwrap_or(u64::MAX),
            tasks: tasks_total,
        },
        history: roadmap_history(conn, &roadmap.id)?,
    })
}

struct RoadmapRow {
    id: String,
    project_key: String,
    slug: String,
    title: String,
    brief: Option<String>,
    status: String,
    ac_entries: Vec<AcEntry>,
}

struct MilestoneRow {
    id: String,
    title: String,
    brief: Option<String>,
    status: String,
    ac_entries: Vec<AcEntry>,
}

struct SpecMeta {
    slug: String,
    title: String,
    status: String,
    milestone_id: Option<String>,
}

fn parse_ac_entries(json: &str, on: &'static str) -> Result<Vec<AcEntry>, ReadError> {
    serde_json::from_str(json).map_err(|_| invalid_value(on, json))
}

fn load_roadmap(conn: &Connection, roadmap_slug: &str) -> Result<RoadmapRow, ReadError> {
    let mut statement = conn.prepare(
        "SELECT id, project_key, slug, title, brief, roadmap_status, ac_json FROM spec_roadmaps
         WHERE slug = ?1",
    )?;
    let rows = statement
        .query_map(params![roadmap_slug], |row| {
            Ok((
                row.get::<_, String>(0)?,
                row.get::<_, String>(1)?,
                row.get::<_, String>(2)?,
                row.get::<_, String>(3)?,
                row.get::<_, Option<String>>(4)?,
                row.get::<_, String>(5)?,
                row.get::<_, String>(6)?,
            ))
        })?
        .collect::<Result<Vec<_>, _>>()?;
    match rows.len() {
        1 => {
            let (id, project_key, slug, title, brief, status, ac_json) = rows
                .into_iter()
                .next()
                .ok_or_else(|| invalid_value("roadmap_slug", "row vanished"))?;
            Ok(RoadmapRow {
                ac_entries: parse_ac_entries(&ac_json, "spec_roadmaps.ac_json")?,
                id,
                project_key,
                slug,
                title,
                brief,
                status,
            })
        }
        0 => Err(invalid_value(
            "roadmap_slug",
            format!("roadmap `{roadmap_slug}` not found"),
        )),
        _ => Err(invalid_value(
            "roadmap_slug",
            format!("roadmap `{roadmap_slug}` is ambiguous across projects"),
        )),
    }
}

fn load_milestones(conn: &Connection, roadmap_id: &str) -> Result<Vec<MilestoneRow>, ReadError> {
    let mut statement = conn.prepare(
        "SELECT id, title, brief, milestone_status, ac_json FROM spec_milestones
         WHERE roadmap_id = ?1 ORDER BY seq ASC",
    )?;
    let rows = statement
        .query_map(params![roadmap_id], |row| {
            Ok((
                row.get::<_, String>(0)?,
                row.get::<_, String>(1)?,
                row.get::<_, Option<String>>(2)?,
                row.get::<_, String>(3)?,
                row.get::<_, String>(4)?,
            ))
        })?
        .collect::<Result<Vec<_>, _>>()?;
    rows.into_iter()
        .map(|(id, title, brief, status, ac_json)| {
            Ok(MilestoneRow {
                ac_entries: parse_ac_entries(&ac_json, "spec_milestones.ac_json")?,
                id,
                title,
                brief,
                status,
            })
        })
        .collect()
}

fn load_roadmap_specs(
    conn: &Connection,
    roadmap_id: &str,
) -> Result<Vec<(String, SpecMeta)>, ReadError> {
    let mut statement = conn.prepare(
        "SELECT s.id, s.slug, s.title, s.spec_status, s.milestone_id
         FROM spec_specs s
         JOIN spec_milestones m ON m.id = s.milestone_id
         WHERE m.roadmap_id = ?1",
    )?;
    let rows = statement
        .query_map(params![roadmap_id], |row| {
            Ok((
                row.get::<_, String>(0)?,
                SpecMeta {
                    slug: row.get(1)?,
                    title: row.get(2)?,
                    status: row.get(3)?,
                    milestone_id: row.get(4)?,
                },
            ))
        })?
        .collect::<Result<Vec<_>, _>>()?;
    Ok(rows)
}

fn spec_slugs(specs: &[(String, SpecMeta)]) -> Vec<String> {
    specs.iter().map(|(_, spec)| spec.slug.clone()).collect()
}

fn spec_ids(specs: &[(String, SpecMeta)]) -> Vec<String> {
    specs.iter().map(|(id, _)| id.clone()).collect()
}

/// 目标 AC（roadmap 层）现态：人工覆写优先，否则对齐 spec 判据集全 met 且命中非空才达标。
fn ac_nodes(
    entries: &[AcEntry],
    specs: &[(String, SpecMeta)],
    states: &HashMap<String, SpecAcState>,
) -> Vec<AcNode> {
    entries
        .iter()
        .map(|entry| AcNode {
            id: entry.id.clone(),
            text: entry.criterion.clone(),
            met: entry.met.unwrap_or_else(|| {
                ac_projection::objective_met(states, &spec_slugs(specs), &entry.criterion)
            }),
        })
        .collect()
}

fn milestone_specs_all_delivered(
    milestone_id: &str,
    specs: &[(String, SpecMeta)],
    states: &HashMap<String, SpecAcState>,
) -> bool {
    let linked: Vec<&SpecMeta> = specs
        .iter()
        .filter(|(_, spec)| spec.milestone_id.as_deref() == Some(milestone_id))
        .map(|(_, spec)| spec)
        .collect();
    !linked.is_empty()
        && linked.iter().all(|meta| {
            meta.status == "completed"
                || states.get(&meta.slug).is_some_and(|state| {
                    state.totals.total > 0 && state.totals.met == state.totals.total
                })
        })
}

fn milestone_xray(
    milestone: &MilestoneRow,
    specs: &[(String, SpecMeta)],
    states: &HashMap<String, SpecAcState>,
) -> MilestoneXray {
    let milestone_specs: Vec<String> = specs
        .iter()
        .filter(|(_, spec)| spec.milestone_id.as_deref() == Some(milestone.id.as_str()))
        .map(|(_, spec)| spec.slug.clone())
        .collect();
    let module_acs = milestone
        .ac_entries
        .iter()
        .map(|entry| {
            let aligned = ac_projection::aligned_specs(states, &milestone_specs, &entry.criterion);
            let display_slugs = if aligned.is_empty() {
                milestone_specs.clone()
            } else {
                aligned.clone()
            };
            let auto_met = if aligned.is_empty() {
                milestone_specs_all_delivered(&milestone.id, specs, states)
            } else {
                ac_projection::objective_met(states, &aligned, &entry.criterion)
            };
            ModuleAc {
                id: entry.id.clone(),
                text: entry.criterion.clone(),
                address: entry.address.clone().unwrap_or_default(),
                met: entry.met.unwrap_or(auto_met),
                spec_slugs: display_slugs,
            }
        })
        .collect();
    MilestoneXray {
        id: milestone.id.clone(),
        title: milestone.title.clone(),
        status: milestone.status.clone(),
        brief: milestone.brief.clone(),
        module_acs,
    }
}
