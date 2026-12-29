//! 规格进度列表（api-usage §2.7）：一条主查询 + 任务/AC 聚合并入同批，
//! 分页外层窗口、`total` 与行数无关；禁止逐 Spec 补读详情。

use rusqlite::{Connection, params};

use crate::studio_read::ac_projection;
use crate::studio_read::types::{ReadError, SpecCard, SpecCardPage};
use crate::studio_read::{page_window, spec_rank};

pub fn spec_cards(
    conn: &Connection,
    project_key: &str,
    milestone_id: Option<&str>,
    offset: u64,
    limit: u64,
) -> Result<SpecCardPage, ReadError> {
    let mut rows = load_spec_rows(conn, project_key, milestone_id)?;
    rows.sort_by(|a, b| {
        spec_rank(&a.status)
            .cmp(&spec_rank(&b.status))
            .then_with(|| b.created_at.cmp(&a.created_at))
            .then_with(|| b.ord.cmp(&a.ord))
    });
    let total = rows.len();
    let (start, count) = page_window(total, offset, limit);
    let page: Vec<SpecRow> = rows.into_iter().skip(start).take(count).collect();
    let cards = assemble(conn, project_key, page)?;
    Ok(SpecCardPage {
        rows: cards,
        total: u64::try_from(total).unwrap_or(u64::MAX),
    })
}

struct SpecRow {
    id: String,
    slug: String,
    title: String,
    status: String,
    created_at: String,
    /// 插入序决胜键（rowid）：同刻并列时按写入序稳定，UUID id 无序禁作决胜。
    ord: i64,
    roadmap_slug: Option<String>,
    milestone_title: Option<String>,
}

fn load_spec_rows(
    conn: &Connection,
    project_key: &str,
    milestone_id: Option<&str>,
) -> Result<Vec<SpecRow>, ReadError> {
    let sql = match milestone_id {
        Some(_) => {
            "SELECT s.id, s.slug, s.title, s.spec_status, s.created_at, m.title, r.slug, s.rowid
             FROM spec_specs s
             LEFT JOIN spec_milestones m ON m.id = s.milestone_id
             LEFT JOIN spec_roadmaps r ON r.id = m.roadmap_id
             WHERE s.project_key = ?1 AND s.milestone_id = ?2"
        }
        None => {
            "SELECT s.id, s.slug, s.title, s.spec_status, s.created_at, m.title, r.slug, s.rowid
             FROM spec_specs s
             LEFT JOIN spec_milestones m ON m.id = s.milestone_id
             LEFT JOIN spec_roadmaps r ON r.id = m.roadmap_id
             WHERE s.project_key = ?1"
        }
    };
    let mut statement = conn.prepare(sql)?;
    let map = |row: &rusqlite::Row<'_>| {
        Ok(SpecRow {
            id: row.get(0)?,
            slug: row.get(1)?,
            title: row.get(2)?,
            status: row.get(3)?,
            created_at: row.get(4)?,
            milestone_title: row.get(5)?,
            roadmap_slug: row.get(6)?,
            ord: row.get(7)?,
        })
    };
    let rows = match milestone_id {
        Some(id) => statement.query_map(params![project_key, id], map)?,
        None => statement.query_map(params![project_key], map)?,
    }
    .collect::<Result<Vec<_>, _>>()?;
    Ok(rows)
}

fn assemble(
    conn: &Connection,
    project_key: &str,
    page: Vec<SpecRow>,
) -> Result<Vec<SpecCard>, ReadError> {
    let slugs: Vec<String> = page.iter().map(|row| row.slug.clone()).collect();
    let mut tasks_by_slug = ac_projection::load_tasks_for_slugs(conn, project_key, &slugs)?;
    let spec_ids: Vec<String> = page.iter().map(|row| row.id.clone()).collect();
    let goals_by_spec = ac_projection::goals_with_acs(conn, &spec_ids)?;
    let mut cards = Vec::with_capacity(page.len());
    for row in page {
        let goals = goals_by_spec.get(&row.id).map_or(&[][..], Vec::as_slice);
        let tasks = tasks_by_slug.remove(&row.slug).unwrap_or_default();
        let state = ac_projection::spec_ac_state_from_tasks(tasks, goals);
        let tasks = &state.tasks;
        cards.push(SpecCard {
            slug: row.slug,
            title: row.title,
            status: row.status,
            roadmap_slug: row.roadmap_slug,
            milestone_title: row.milestone_title,
            tasks_done: u64::try_from(
                tasks
                    .iter()
                    .filter(|task| task.status == "completed")
                    .count(),
            )
            .unwrap_or(u64::MAX),
            tasks_total: u64::try_from(tasks.len()).unwrap_or(u64::MAX),
            debt_count: u64::try_from(
                tasks
                    .iter()
                    .filter(|task| {
                        task.settlement.as_ref().is_some_and(|settlement| {
                            ac_projection::debt_of(settlement.evidence_json.as_deref()).is_some()
                        })
                    })
                    .count(),
            )
            .unwrap_or(u64::MAX),
            ac_met: state.totals.met,
            ac_total: state.totals.total,
        });
    }
    Ok(cards)
}
