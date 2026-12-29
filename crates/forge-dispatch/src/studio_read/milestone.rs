//! 里程碑视图（api-usage §4.2）：milestone 行 + product / module AC + spec 进度 +
//! Bug 卡首页 + 流转史，一次调用装配；弹窗字段全部来自返回体，不补读。

use std::collections::HashMap;

use rusqlite::{Connection, params};

use crate::studio_read::ac_projection::{self, SpecAcState};
use crate::studio_read::types::{
    AcNode, MilestoneHead, MilestoneModuleAc, MilestoneView, ReadError, SpecProgress,
};
use crate::studio_read::{BUG_FIRST_PAGE, bug_cards, invalid_value, milestone_history};
use forge_spec::repos::AcEntry;

pub fn milestone_view(conn: &Connection, milestone_id: &str) -> Result<MilestoneView, ReadError> {
    let milestone = load_milestone(conn, milestone_id)?;
    let specs = load_specs(conn, milestone_id)?;
    let tasks_by_slug =
        ac_projection::load_tasks_for_slugs(conn, &milestone.project_key, &spec_slugs(&specs))?;
    let goals_by_spec = ac_projection::goals_with_acs(conn, &spec_ids(&specs))?;
    let mut states: HashMap<String, SpecAcState> = HashMap::new();
    for (spec_id, meta) in &specs {
        let goals = goals_by_spec.get(spec_id).map_or(&[][..], Vec::as_slice);
        let tasks = tasks_by_slug.get(&meta.slug).cloned().unwrap_or_default();
        let state = ac_projection::spec_ac_state_from_tasks(tasks, goals);
        states.insert(meta.slug.clone(), state);
    }

    let product_acs = milestone
        .roadmap_ac_entries
        .iter()
        .map(|entry| AcNode {
            id: entry.id.clone(),
            text: entry.criterion.clone(),
            met: entry.met.unwrap_or_else(|| {
                ac_projection::objective_met(&states, &spec_slugs(&specs), &entry.criterion)
            }),
        })
        .collect();
    let module_acs: Vec<MilestoneModuleAc> = milestone
        .ac_entries
        .iter()
        .map(|entry| module_ac(entry, &specs, &tasks_by_slug, &states))
        .collect();
    let ac_total = u64::try_from(module_acs.len()).unwrap_or(u64::MAX);
    Ok(MilestoneView {
        milestone: MilestoneHead {
            id: milestone.id.clone(),
            title: milestone.title.clone(),
            note: milestone.brief.clone(),
            status: milestone.status.clone(),
            ac_done: module_acs.iter().filter(|ac| ac.met).count() as u64,
            ac_total,
            roadmap_slug: milestone.roadmap_slug.clone(),
        },
        product_acs,
        module_acs,
        bugs: bug_cards(
            conn,
            &milestone.project_key,
            &spec_slugs(&specs),
            BUG_FIRST_PAGE,
        )?,
        history: milestone_history(conn, milestone_id)?,
    })
}

struct MilestoneRow {
    id: String,
    project_key: String,
    title: String,
    brief: Option<String>,
    status: String,
    ac_entries: Vec<AcEntry>,
    roadmap_slug: String,
    roadmap_ac_entries: Vec<AcEntry>,
}

struct SpecMeta {
    slug: String,
    title: String,
    status: String,
}

fn parse_ac_entries(json: &str, on: &'static str) -> Result<Vec<AcEntry>, ReadError> {
    serde_json::from_str(json).map_err(|_| invalid_value(on, json))
}

fn load_milestone(conn: &Connection, milestone_id: &str) -> Result<MilestoneRow, ReadError> {
    let mut statement = conn.prepare(
        "SELECT m.id, r.project_key, m.title, m.brief, m.milestone_status, m.ac_json,
                r.slug, r.ac_json
         FROM spec_milestones m JOIN spec_roadmaps r ON r.id = m.roadmap_id
         WHERE m.id = ?1",
    )?;
    let rows = statement
        .query_map(params![milestone_id], |row| {
            Ok((
                row.get::<_, String>(0)?,
                row.get::<_, String>(1)?,
                row.get::<_, String>(2)?,
                row.get::<_, Option<String>>(3)?,
                row.get::<_, String>(4)?,
                row.get::<_, String>(5)?,
                row.get::<_, String>(6)?,
                row.get::<_, String>(7)?,
            ))
        })?
        .collect::<Result<Vec<_>, _>>()?;
    match rows.len() {
        1 => {
            let (id, project_key, title, brief, status, ac_json, roadmap_slug, roadmap_ac_json) =
                rows.into_iter()
                    .next()
                    .ok_or_else(|| invalid_value("milestone_id", "row vanished"))?;
            Ok(MilestoneRow {
                ac_entries: parse_ac_entries(&ac_json, "spec_milestones.ac_json")?,
                roadmap_ac_entries: parse_ac_entries(&roadmap_ac_json, "spec_roadmaps.ac_json")?,
                id,
                project_key,
                title,
                brief,
                status,
                roadmap_slug,
            })
        }
        0 => Err(invalid_value(
            "milestone_id",
            format!("milestone `{milestone_id}` not found"),
        )),
        _ => Err(invalid_value(
            "milestone_id",
            "milestone ids are globally unique",
        )),
    }
}

fn load_specs(conn: &Connection, milestone_id: &str) -> Result<Vec<(String, SpecMeta)>, ReadError> {
    let mut statement = conn
        .prepare("SELECT id, slug, title, spec_status FROM spec_specs WHERE milestone_id = ?1")?;
    let rows = statement
        .query_map(params![milestone_id], |row| {
            Ok((
                row.get::<_, String>(0)?,
                SpecMeta {
                    slug: row.get(1)?,
                    title: row.get(2)?,
                    status: row.get(3)?,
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

fn specs_all_delivered(
    specs: &[(String, SpecMeta)],
    states: &HashMap<String, SpecAcState>,
) -> bool {
    !specs.is_empty()
        && specs.iter().all(|(_, meta)| {
            meta.status == "completed"
                || states.get(&meta.slug).is_some_and(|state| {
                    state.totals.total > 0 && state.totals.met == state.totals.total
                })
        })
}

fn module_ac(
    entry: &AcEntry,
    specs: &[(String, SpecMeta)],
    tasks_by_slug: &HashMap<String, Vec<ac_projection::ContainerTask>>,
    states: &HashMap<String, SpecAcState>,
) -> MilestoneModuleAc {
    let all_slugs = spec_slugs(specs);
    let aligned = ac_projection::aligned_specs(states, &all_slugs, &entry.criterion);
    let display_slugs = if aligned.is_empty() {
        all_slugs
    } else {
        aligned.clone()
    };
    let auto_met = if aligned.is_empty() {
        specs_all_delivered(specs, states)
    } else {
        ac_projection::objective_met(states, &aligned, &entry.criterion)
    };
    let spec_progress = display_slugs
        .iter()
        .filter_map(|slug| {
            let state = states.get(slug)?;
            let tasks = tasks_by_slug.get(slug)?;
            let meta = specs
                .iter()
                .find(|(_, spec)| &spec.slug == slug)
                .map(|(_, spec)| spec)?;
            Some(SpecProgress {
                slug: slug.clone(),
                title: meta.title.clone(),
                status: meta.status.clone(),
                ac_met: state.totals.met,
                ac_total: state.totals.total,
                tasks_done: u64::try_from(
                    tasks
                        .iter()
                        .filter(|task| task.status == "completed")
                        .count(),
                )
                .unwrap_or(u64::MAX),
                tasks_total: u64::try_from(tasks.len()).unwrap_or(u64::MAX),
            })
        })
        .collect();
    MilestoneModuleAc {
        id: entry.id.clone(),
        text: entry.criterion.clone(),
        address: entry.address.clone().unwrap_or_default(),
        met: entry.met.unwrap_or(auto_met),
        spec_slugs: display_slugs,
        spec_progress,
    }
}
