use std::collections::{HashMap, HashSet};

use rusqlite::{Connection, OptionalExtension, params, params_from_iter};

use crate::events::{DispatchEvent, SQL_LIST_BY_SCOPE};
use crate::schedule::{ActiveSchedule, active_head_of, fold_schedules};
use crate::studio_read::attempts::map_event_row;
use crate::studio_read::sql_placeholders;
use crate::studio_read::types::{
    ClosedScheduleSummary, OpenScheduleView, ProjectScheduleView, ReadError, SchedulableSpecRow,
    ScheduleNodeView,
};

const SQL_LATEST_WORKTREE_FOR_SLUG: &str =
    "SELECT seq, json_extract(payload_json, '$.worktree') AS worktree
     FROM dispatch_events INDEXED BY idx_dispatch_events_attempt_claimed
     WHERE project_key = ?1
       AND slug = ?2
       AND stream = 'attempt'
       AND event_type = 'attempt.claimed'
       AND json_extract(payload_json, '$.worktree') IS NOT NULL
       AND length(trim(json_extract(payload_json, '$.worktree'))) > 0
     ORDER BY seq DESC
     LIMIT 1";

pub(crate) fn project_schedule(
    conn: &Connection,
    project_key: &str,
) -> Result<ProjectScheduleView, ReadError> {
    let events = load_schedule_events(conn, project_key)?;
    if events.is_empty() {
        return Ok(ProjectScheduleView::default());
    }
    let multi = fold_schedules(&events);
    let all_slugs = collect_unique_slugs(&multi.open);
    let (spec_map, task_map, wt_map) = if all_slugs.is_empty() {
        (HashMap::new(), HashMap::new(), HashMap::new())
    } else {
        (
            load_spec_meta(conn, project_key, &all_slugs)?,
            load_task_counts(conn, project_key, &all_slugs)?,
            load_latest_worktrees(conn, project_key, &all_slugs)?,
        )
    };

    let mut open: Vec<OpenScheduleView> = multi
        .open
        .iter()
        .map(|chain| build_open_view(chain, &spec_map, &task_map, &wt_map))
        .collect();
    mark_worktree_conflicts(&mut open);

    let history = multi
        .history
        .into_iter()
        .map(|item| ClosedScheduleSummary {
            chain_id: item.chain_id,
            slugs: item.slugs,
            done: item.done,
            created_at: item.created_at,
            stopped_at: item.stopped_at,
            reason: item.reason,
            close_kind: item.close_kind,
        })
        .collect();

    Ok(ProjectScheduleView { open, history })
}

pub(crate) fn schedulable_specs(
    conn: &Connection,
    project_key: &str,
) -> Result<Vec<SchedulableSpecRow>, ReadError> {
    let mut statement = conn.prepare(
        "SELECT slug, title, spec_status
         FROM spec_specs
         WHERE project_key = ?1 AND spec_status IN ('in_progress', 'approved')
         ORDER BY CASE spec_status WHEN 'in_progress' THEN 0 ELSE 1 END, rowid ASC",
    )?;
    let rows = statement
        .query_map(params![project_key], |row| {
            Ok((
                row.get::<_, String>(0)?,
                row.get::<_, String>(1)?,
                row.get::<_, String>(2)?,
            ))
        })?
        .collect::<Result<Vec<_>, _>>()?;
    if rows.is_empty() {
        return Ok(Vec::new());
    }
    let slugs: Vec<String> = rows.iter().map(|(slug, _, _)| slug.clone()).collect();
    let task_map = load_task_counts(conn, project_key, &slugs)?;
    Ok(rows
        .into_iter()
        .map(|(slug, title, status)| {
            let (task_done, task_total) = task_map.get(&slug).copied().unwrap_or((0, 0));
            SchedulableSpecRow {
                slug,
                title,
                status,
                task_done,
                task_total,
            }
        })
        .collect())
}

fn load_schedule_events(
    conn: &Connection,
    project_key: &str,
) -> Result<Vec<DispatchEvent>, ReadError> {
    let mut statement = conn.prepare(SQL_LIST_BY_SCOPE)?;
    let rows = statement
        .query_map(
            params![project_key, "schedule", Option::<&str>::None],
            map_event_row,
        )?
        .collect::<Result<Vec<_>, _>>()?;
    Ok(rows)
}

fn collect_unique_slugs(open: &[ActiveSchedule]) -> Vec<String> {
    let mut seen = HashSet::new();
    let mut out = Vec::new();
    for chain in open {
        for slug in &chain.slugs {
            if seen.insert(slug.clone()) {
                out.push(slug.clone());
            }
        }
    }
    out
}

fn load_spec_meta(
    conn: &Connection,
    project_key: &str,
    slugs: &[String],
) -> Result<HashMap<String, (String, String)>, ReadError> {
    let sql = format!(
        "SELECT slug, title, spec_status FROM spec_specs WHERE project_key = ?1 AND slug IN ({})",
        sql_placeholders(slugs.len())
    );
    let mut statement = conn.prepare(&sql)?;
    let bind: Vec<&str> = std::iter::once(project_key)
        .chain(slugs.iter().map(String::as_str))
        .collect();
    let rows = statement
        .query_map(params_from_iter(bind), |row| {
            Ok((
                row.get::<_, String>(0)?,
                (row.get::<_, String>(1)?, row.get::<_, String>(2)?),
            ))
        })?
        .collect::<Result<Vec<_>, _>>()?;
    Ok(rows.into_iter().collect())
}

fn load_task_counts(
    conn: &Connection,
    project_key: &str,
    slugs: &[String],
) -> Result<HashMap<String, (u64, u64)>, ReadError> {
    let sql = format!(
        "SELECT slug,
                COUNT(*) AS task_total,
                COALESCE(SUM(CASE WHEN task_status = 'completed' THEN 1 ELSE 0 END), 0) AS task_done
         FROM task_tasks
         WHERE project_key = ?1 AND slug IN ({})
         GROUP BY slug",
        sql_placeholders(slugs.len())
    );
    let mut statement = conn.prepare(&sql)?;
    let bind: Vec<&str> = std::iter::once(project_key)
        .chain(slugs.iter().map(String::as_str))
        .collect();
    let rows = statement
        .query_map(params_from_iter(bind), |row| {
            let slug: String = row.get(0)?;
            let total = u64::try_from(row.get::<_, i64>(1)?).unwrap_or(0);
            let done = u64::try_from(row.get::<_, i64>(2)?).unwrap_or(0);
            Ok((slug, (done, total)))
        })?
        .collect::<Result<Vec<_>, _>>()?;
    Ok(rows.into_iter().collect())
}

fn load_latest_worktrees(
    conn: &Connection,
    project_key: &str,
    slugs: &[String],
) -> Result<HashMap<String, (i64, String)>, ReadError> {
    let mut statement = conn.prepare(SQL_LATEST_WORKTREE_FOR_SLUG)?;
    let mut out = HashMap::new();
    for slug in slugs {
        let hit = statement
            .query_row(params![project_key, slug], |row| {
                Ok((row.get::<_, i64>(0)?, row.get::<_, String>(1)?))
            })
            .optional()?;
        if let Some((seq, wt)) = hit {
            let trimmed = wt.trim();
            if !trimmed.is_empty() {
                out.insert(slug.clone(), (seq, trimmed.to_owned()));
            }
        }
    }
    Ok(out)
}

fn build_open_view(
    chain: &ActiveSchedule,
    spec_map: &HashMap<String, (String, String)>,
    task_map: &HashMap<String, (u64, u64)>,
    wt_map: &HashMap<String, (i64, String)>,
) -> OpenScheduleView {
    let head = active_head_of(chain).map(str::to_owned);
    let worktree = resolve_chain_worktree(chain, head.as_deref(), wt_map);
    let nodes = chain
        .slugs
        .iter()
        .map(|slug| {
            let (title, spec_status) = spec_map.get(slug).map_or_else(
                || (slug.clone(), None),
                |(title, status)| (title.clone(), Some(status.clone())),
            );
            let (task_done, task_total) = task_map.get(slug).copied().unwrap_or((0, 0));
            ScheduleNodeView {
                slug: slug.clone(),
                title,
                spec_status,
                task_done,
                task_total,
                done: chain.done.contains(slug),
                is_head: head.as_deref() == Some(slug.as_str()),
            }
        })
        .collect();
    OpenScheduleView {
        chain_id: chain.chain_id.clone(),
        created_at: chain.created_at.clone(),
        head,
        worktree,
        worktree_conflict: false,
        nodes,
    }
}

fn resolve_chain_worktree(
    chain: &ActiveSchedule,
    head: Option<&str>,
    wt_map: &HashMap<String, (i64, String)>,
) -> Option<String> {
    if let Some(head_slug) = head
        && let Some((_, wt)) = wt_map.get(head_slug)
    {
        return Some(wt.clone());
    }
    chain
        .slugs
        .iter()
        .filter_map(|slug| wt_map.get(slug))
        .max_by_key(|(seq, _)| *seq)
        .map(|(_, wt)| wt.clone())
}

fn mark_worktree_conflicts(open: &mut [OpenScheduleView]) {
    let mut counts: HashMap<String, usize> = HashMap::new();
    for chain in open.iter() {
        if let Some(wt) = chain.worktree.as_deref() {
            let key = normalize_worktree_key(wt);
            if !key.is_empty() {
                *counts.entry(key).or_insert(0) += 1;
            }
        }
    }
    for chain in open.iter_mut() {
        chain.worktree_conflict = chain
            .worktree
            .as_deref()
            .map(normalize_worktree_key)
            .is_some_and(|key| counts.get(&key).copied().unwrap_or(0) >= 2);
    }
}

fn normalize_worktree_key(path: &str) -> String {
    let normalized = path.trim().replace('\\', "/");
    let trimmed = if normalized.len() > 1 {
        normalized.trim_end_matches('/')
    } else {
        normalized.as_str()
    };
    if cfg!(windows) || cfg!(target_os = "macos") {
        trimmed.to_ascii_lowercase()
    } else {
        trimmed.to_owned()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn chain_with_worktree(chain_id: &str, worktree: Option<&str>) -> OpenScheduleView {
        OpenScheduleView {
            chain_id: chain_id.to_owned(),
            created_at: "2026-06-01T08:00:00.000Z".to_owned(),
            head: None,
            worktree: worktree.map(str::to_owned),
            worktree_conflict: false,
            nodes: Vec::new(),
        }
    }

    #[test]
    fn worktree_conflict_marks_only_matching_non_empty_paths() {
        let mut open = vec![
            chain_with_worktree("c1", Some("/repo/wt-a/")),
            chain_with_worktree("c2", Some("/repo/wt-a")),
            chain_with_worktree("c3", Some("/repo/wt-b")),
            chain_with_worktree("c4", None),
            chain_with_worktree("c5", None),
        ];
        mark_worktree_conflicts(&mut open);
        assert!(open[0].worktree_conflict);
        assert!(open[1].worktree_conflict);
        assert!(!open[2].worktree_conflict);
        assert!(!open[3].worktree_conflict);
        assert!(!open[4].worktree_conflict);
    }

    #[test]
    fn resolve_chain_worktree_prefers_head_then_latest_claimed_in_chain() {
        let chain = ActiveSchedule {
            chain_id: "c1".to_owned(),
            slugs: vec!["s1".to_owned(), "s2".to_owned(), "s3".to_owned()],
            done: vec!["s1".to_owned()],
            created_at: "2026-06-01T08:00:00.000Z".to_owned(),
        };
        let mut wt_map = HashMap::new();
        wt_map.insert("s1".to_owned(), (10, "/repo/wt-1".to_owned()));
        wt_map.insert("s3".to_owned(), (20, "/repo/wt-3".to_owned()));
        assert_eq!(
            resolve_chain_worktree(&chain, Some("s2"), &wt_map).as_deref(),
            Some("/repo/wt-3")
        );
        wt_map.insert("s2".to_owned(), (5, "/repo/wt-head".to_owned()));
        assert_eq!(
            resolve_chain_worktree(&chain, Some("s2"), &wt_map).as_deref(),
            Some("/repo/wt-head")
        );
    }
}
