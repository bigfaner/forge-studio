//! 规格详情卡（api-usage §5.1）：head / kpi / goals+AC 证据 / 任务 DAG / Bug 卡 /
//! 流转史 / checkpoints + docs，常量条数查询；`query_task` 不在装配期调用。

use rusqlite::{Connection, OptionalExtension, params};

use crate::studio_read::ac_projection;
use crate::studio_read::types::{
    AcEvidence, CheckpointMetrics, CheckpointSnapshot, DocRef, GoalNode, Inspector, ReadError,
    SpecDetailCard, SpecDetailHead, SpecKpi, TaskCard,
};
use crate::studio_read::{BUG_FIRST_PAGE, bug_cards, invalid_value, spec_history, task_rank};

pub fn spec_detail_card(conn: &Connection, slug: &str) -> Result<SpecDetailCard, ReadError> {
    let head = load_head(conn, slug)?;
    let goals = ac_projection::goals_with_acs(conn, std::slice::from_ref(&head.spec_id))?
        .remove(&head.spec_id)
        .unwrap_or_default();
    let tasks = ac_projection::load_tasks_for_slugs(
        conn,
        &head.project_key,
        std::slice::from_ref(&head.slug),
    )?
    .remove(&head.slug)
    .unwrap_or_default();
    let edges = load_edges(conn, &head.project_key, &head.slug)?;
    let (goal_nodes, ac_met, ac_total) = build_goal_nodes(&goals, &tasks);
    let matched_ids: std::collections::HashSet<String> = goal_nodes
        .iter()
        .flat_map(|goal| goal.acs.iter())
        .flat_map(|ac| ac.tasks.iter())
        .map(|reference| reference.task_id.clone())
        .collect();
    let standalone_evidence = ac_projection::standalone_evidence_projection(&tasks, &matched_ids);
    let kpi = kpi_of(&tasks, ac_met, ac_total);

    Ok(SpecDetailCard {
        head: SpecDetailHead {
            slug: head.slug.clone(),
            title: head.title.clone(),
            roadmap_slug: head.roadmap_slug.clone(),
            milestone_title: head.milestone_title.clone(),
            status: head.status.clone(),
            tiers: head.tiers,
        },
        kpi,
        goals: goal_nodes,
        standalone_evidence,
        tasks: task_cards(&tasks, &edges, &head.slug),
        bugs: bug_cards(
            conn,
            &head.project_key,
            std::slice::from_ref(&head.slug),
            BUG_FIRST_PAGE,
        )?,
        history: spec_history(conn, &head.spec_id)?,
        inspector: Inspector {
            checkpoints: load_checkpoints(conn, &head.project_key, &head.slug)?,
            docs: load_docs(conn, &head.spec_id)?,
        },
    })
}

fn kpi_of(tasks: &[ac_projection::ContainerTask], ac_met: u64, ac_total: u64) -> SpecKpi {
    let count = |status: &str| -> u64 {
        u64::try_from(tasks.iter().filter(|task| task.status == status).count()).unwrap_or(u64::MAX)
    };
    SpecKpi {
        tasks_total: u64::try_from(tasks.len()).unwrap_or(u64::MAX),
        tasks_done: count("completed"),
        in_progress: count("in_progress"),
        blocked: count("blocked"),
        ac_met,
        ac_total,
    }
}

fn task_cards(tasks: &[ac_projection::ContainerTask], edges: &[Edge], slug: &str) -> Vec<TaskCard> {
    let mut cards: Vec<TaskCard> = tasks
        .iter()
        .map(|task| TaskCard {
            id: task.id.clone(),
            slug: slug.to_owned(),
            local_id: task.local_id.clone(),
            title: task.title.clone(),
            status: task.status.clone(),
            expert: (!task.expert.is_empty()).then(|| task.expert.clone()),
            deps: edges
                .iter()
                .filter(|edge| edge.task_id == task.id)
                .map(|edge| edge.prerequisite_id.clone())
                .collect(),
            waiting_on_me: edges
                .iter()
                .filter(|edge| edge.prerequisite_id == task.id)
                .map(|edge| edge.task_id.clone())
                .collect(),
        })
        .collect();
    cards.sort_by_key(|task| task_rank(&task.status));
    cards
}

fn build_goal_nodes(
    goals: &[ac_projection::GoalAcs],
    tasks: &[ac_projection::ContainerTask],
) -> (Vec<GoalNode>, u64, u64) {
    let mut ac_met = 0u64;
    let mut ac_total = 0u64;
    let nodes = goals
        .iter()
        .map(|goal| GoalNode {
            id: goal.goal_id.clone(),
            title: goal.title.clone(),
            acs: goal
                .acs
                .iter()
                .map(|ac| {
                    let (agg, refs) = ac_projection::ac_evidence_projection(tasks, &ac.criterion);
                    ac_total += 1;
                    if agg == ac_projection::AcAggregate::Met {
                        ac_met += 1;
                    }
                    let status = match agg {
                        ac_projection::AcAggregate::Met => "met",
                        ac_projection::AcAggregate::Unmet => "unmet",
                        ac_projection::AcAggregate::NoTaskData => "no-task-data",
                    };
                    AcEvidence {
                        id: ac.id.clone(),
                        text: ac.criterion.clone(),
                        status: status.to_owned(),
                        tasks: refs,
                    }
                })
                .collect(),
        })
        .collect();
    (nodes, ac_met, ac_total)
}

struct Head {
    spec_id: String,
    project_key: String,
    slug: String,
    title: String,
    status: String,
    tiers: Vec<String>,
    roadmap_slug: Option<String>,
    milestone_title: Option<String>,
}

fn load_head(conn: &Connection, slug: &str) -> Result<Head, ReadError> {
    let mut statement = conn.prepare(
        "SELECT s.id, s.project_key, s.slug, s.title, s.spec_status, s.tiers_json, m.title, r.slug
         FROM spec_specs s
         LEFT JOIN spec_milestones m ON m.id = s.milestone_id
         LEFT JOIN spec_roadmaps r ON r.id = m.roadmap_id
         WHERE s.slug = ?1",
    )?;
    let rows = statement
        .query_map(params![slug], |row| {
            Ok((
                row.get::<_, String>(0)?,
                row.get::<_, String>(1)?,
                row.get::<_, String>(2)?,
                row.get::<_, String>(3)?,
                row.get::<_, String>(4)?,
                row.get::<_, String>(5)?,
                row.get::<_, Option<String>>(6)?,
                row.get::<_, Option<String>>(7)?,
            ))
        })?
        .collect::<Result<Vec<_>, _>>()?;
    match rows.len() {
        1 => {
            let (
                spec_id,
                project_key,
                slug,
                title,
                status,
                tiers_json,
                milestone_title,
                roadmap_slug,
            ) = rows
                .into_iter()
                .next()
                .ok_or_else(|| invalid_value("slug", "row vanished"))?;
            let tiers: Vec<String> = serde_json::from_str(&tiers_json)
                .map_err(|_| invalid_value("spec_specs.tiers_json", tiers_json))?;
            Ok(Head {
                spec_id,
                project_key,
                slug,
                title,
                status,
                tiers,
                roadmap_slug,
                milestone_title,
            })
        }
        0 => Err(invalid_value("slug", format!("spec `{slug}` not found"))),
        _ => Err(invalid_value(
            "slug",
            format!("spec `{slug}` is ambiguous across projects"),
        )),
    }
}

#[derive(PartialEq, Eq, PartialOrd, Ord)]
struct Edge {
    task_id: String,
    prerequisite_id: String,
}

/// 容器任务依赖边（deps 与 waiting_on_me 同一批读，双向两次各一条 SQL）。
fn load_edges(conn: &Connection, project_key: &str, slug: &str) -> Result<Vec<Edge>, ReadError> {
    let statement = conn.prepare(
        "SELECT e.task_id, e.prerequisite_id FROM task_edges e
         JOIN task_tasks t ON t.id = e.task_id
         WHERE t.project_key = ?1 AND t.slug = ?2",
    )?;
    let mut edges = query_edges(statement, params![project_key, slug])?;
    let statement = conn.prepare(
        "SELECT e.task_id, e.prerequisite_id FROM task_edges e
         JOIN task_tasks t ON t.id = e.prerequisite_id
         WHERE t.project_key = ?1 AND t.slug = ?2",
    )?;
    edges.extend(query_edges(statement, params![project_key, slug])?);
    edges.sort();
    edges.dedup();
    Ok(edges)
}

fn query_edges(
    mut statement: rusqlite::Statement<'_>,
    params: impl rusqlite::Params,
) -> Result<Vec<Edge>, ReadError> {
    let rows = statement
        .query_map(params, |row| {
            Ok(Edge {
                task_id: row.get(0)?,
                prerequisite_id: row.get(1)?,
            })
        })?
        .collect::<Result<Vec<_>, _>>()?;
    Ok(rows)
}

fn load_checkpoints(
    conn: &Connection,
    project_key: &str,
    slug: &str,
) -> Result<CheckpointMetrics, ReadError> {
    let (total, merged): (i64, i64) = conn.query_row(
        "SELECT COUNT(*), COALESCE(SUM(mark = 'merged'), 0) FROM task_checkpoints
         WHERE project_key = ?1 AND slug = ?2",
        params![project_key, slug],
        |row| Ok((row.get(0)?, row.get(1)?)),
    )?;
    // 表无 seq 列；只追加（触发器禁改禁删）保证 rowid 单调即写入序，UUID id 不可作序键。
    let snapshots = conn
        .query_row(
            "SELECT tasks_total, commits_total, fixes_total, evidence_debts_total
             FROM task_checkpoints
             WHERE project_key = ?1 AND slug = ?2
             ORDER BY created_at DESC, rowid DESC LIMIT 1",
            params![project_key, slug],
            |row| {
                Ok(CheckpointSnapshot {
                    tasks_total: u64::try_from(row.get::<_, i64>(0)?).unwrap_or(u64::MAX),
                    commits_total: u64::try_from(row.get::<_, i64>(1)?).unwrap_or(u64::MAX),
                    fixes_total: u64::try_from(row.get::<_, i64>(2)?).unwrap_or(u64::MAX),
                    evidence_debts_total: u64::try_from(row.get::<_, i64>(3)?).unwrap_or(u64::MAX),
                })
            },
        )
        .optional()?;
    Ok(CheckpointMetrics {
        total: u64::try_from(total).unwrap_or(u64::MAX),
        completed: u64::try_from(merged).unwrap_or(u64::MAX),
        snapshots,
    })
}

fn load_docs(conn: &Connection, spec_id: &str) -> Result<Vec<DocRef>, ReadError> {
    let mut statement =
        conn.prepare("SELECT rel_path FROM spec_docs WHERE spec_id = ?1 ORDER BY rel_path")?;
    let rows = statement
        .query_map(params![spec_id], |row| row.get::<_, String>(0))?
        .collect::<Result<Vec<_>, _>>()?;
    Ok(rows
        .into_iter()
        .map(|rel_path| {
            let path = std::path::Path::new(&rel_path);
            DocRef {
                name: path.file_name().map_or_else(
                    || rel_path.clone(),
                    |name| name.to_string_lossy().into_owned(),
                ),
                dir: path
                    .parent()
                    .map_or_else(String::new, |dir| dir.to_string_lossy().into_owned()),
                path: rel_path,
            }
        })
        .collect())
}
