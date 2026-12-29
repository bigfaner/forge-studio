//! 过程事件流读面：`list_timeline` 三源（dispatch_events 六流 + task_records +
//! 规格流转——第三源行集由 forge-spec 前置读面注入），`list_audit` 只收 task_records 与 dispatch 事件；
//! 过滤、`(created_at DESC, ord DESC)` 归并排序与 offset/limit 窗口由内核承担。

use forge_spec::service::ProjectTransitionRow;
use rusqlite::{Connection, params};

use crate::errors::DispatchError;

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum TimelineStream {
    Dispatch,
    TaskRecord,
    SpecTransition,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TimelineFilter {
    pub streams: Vec<TimelineStream>,
    pub kinds: Vec<String>,
}

impl TimelineFilter {
    #[must_use]
    pub fn all() -> Self {
        Self {
            streams: Vec::new(),
            kinds: Vec::new(),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TimelineRow {
    pub created_at: String,
    pub id: String,
    /// 插入序决胜键：dispatch 取 `seq`、task_record 取 `rowid`、spec 流转取注入清单位序。
    pub ord: u64,
    pub source: TimelineStream,
    pub stream_label: String,
    pub kind: String,
    pub title: String,
    pub ref_path: Option<String>,
    pub actor: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TimelinePage {
    pub rows: Vec<TimelineRow>,
    pub total: u64,
}

/// 两 SQL 源合并查询正本；导出供集成测跑 `EXPLAIN QUERY PLAN` 取证（索引命中）。
pub const SQL_DISPATCH_AND_TASK_RECORDS: &str = "
SELECT e.created_at AS created_at, e.id, e.stream, e.event_type,
       COALESCE(e.slug, e.entity_id, e.id), '', '', NULL, NULL, e.seq AS ord
FROM dispatch_events e
WHERE e.project_key = ?1
UNION ALL
SELECT r.created_at AS created_at, r.id, 'task-record', r.verb, t.title, r.from_status, r.to_status, NULL, r.actor, r.rowid AS ord
FROM task_records r
JOIN task_tasks t ON t.id = r.task_id
WHERE t.project_key = ?1";

/// 审计流水面：范围限 task_records（actor 不筛，三值全收）与 dispatch 事件，
/// 规格域流转不入。排序与分页在 SQL 侧完成。
pub fn list_audit(
    conn: &Connection,
    project_key: &str,
    offset: u64,
    limit: u64,
) -> Result<TimelinePage, DispatchError> {
    let total = count_two_sql_sources(conn, project_key)?;
    let start = offset.min(total);
    let count = limit.min(total - start);
    if count == 0 {
        return Ok(TimelinePage {
            rows: Vec::new(),
            total,
        });
    }
    let rows = query_two_sql_sources_window(conn, project_key, start, count)?;
    Ok(TimelinePage { rows, total })
}

pub fn list_timeline(
    conn: &Connection,
    spec_transitions: &[ProjectTransitionRow],
    project_key: &str,
    filter: &TimelineFilter,
    offset: u64,
    limit: u64,
) -> Result<TimelinePage, DispatchError> {
    if filter.kinds.is_empty() {
        return list_timeline_bounded(conn, spec_transitions, project_key, filter, offset, limit);
    }
    let mut rows = query_two_sql_sources(conn, project_key)?;
    rows.extend(spec_source_rows(spec_transitions));
    rows.retain(|row| filter.allows(row));
    rows.sort_by(newest_first);
    Ok(page(rows, offset, limit))
}

fn list_timeline_bounded(
    conn: &Connection,
    spec_transitions: &[ProjectTransitionRow],
    project_key: &str,
    filter: &TimelineFilter,
    offset: u64,
    limit: u64,
) -> Result<TimelinePage, DispatchError> {
    let want_dispatch =
        filter.streams.is_empty() || filter.streams.contains(&TimelineStream::Dispatch);
    let want_task =
        filter.streams.is_empty() || filter.streams.contains(&TimelineStream::TaskRecord);
    let want_spec =
        filter.streams.is_empty() || filter.streams.contains(&TimelineStream::SpecTransition);
    let dispatch_total = if want_dispatch {
        count_dispatch_events(conn, project_key)?
    } else {
        0
    };
    let task_total = if want_task {
        count_task_records(conn, project_key)?
    } else {
        0
    };
    let spec_total = if want_spec {
        spec_transitions.len() as u64
    } else {
        0
    };
    let total = dispatch_total
        .saturating_add(task_total)
        .saturating_add(spec_total);
    let start = offset.min(total);
    let count = limit.min(total - start);
    if count == 0 {
        return Ok(TimelinePage {
            rows: Vec::new(),
            total,
        });
    }
    let fetch_cap = start.saturating_add(count);
    let mut rows = Vec::new();
    if want_dispatch && want_task {
        rows.extend(query_two_sql_sources_window(
            conn,
            project_key,
            0,
            fetch_cap,
        )?);
    } else if want_dispatch {
        rows.extend(query_dispatch_window(conn, project_key, fetch_cap)?);
    } else if want_task {
        rows.extend(query_task_records_window(conn, project_key, fetch_cap)?);
    }
    if want_spec {
        rows.extend(spec_source_rows(spec_transitions));
    }
    rows.sort_by(newest_first);
    let rows = rows
        .into_iter()
        .skip(usize::try_from(start).unwrap_or(usize::MAX))
        .take(usize::try_from(count).unwrap_or(usize::MAX))
        .collect();
    Ok(TimelinePage { rows, total })
}

fn count_dispatch_events(conn: &Connection, project_key: &str) -> Result<u64, DispatchError> {
    let count: i64 = conn.query_row(
        "SELECT COUNT(*) FROM dispatch_events WHERE project_key = ?1",
        params![project_key],
        |row| row.get(0),
    )?;
    Ok(u64::try_from(count).unwrap_or(0))
}

fn count_task_records(conn: &Connection, project_key: &str) -> Result<u64, DispatchError> {
    let count: i64 = conn.query_row(
        "SELECT COUNT(*) FROM task_records r JOIN task_tasks t ON t.id = r.task_id WHERE t.project_key = ?1",
        params![project_key],
        |row| row.get(0),
    )?;
    Ok(u64::try_from(count).unwrap_or(0))
}

fn count_two_sql_sources(conn: &Connection, project_key: &str) -> Result<u64, DispatchError> {
    Ok(count_dispatch_events(conn, project_key)?
        .saturating_add(count_task_records(conn, project_key)?))
}

fn query_two_sql_sources_window(
    conn: &Connection,
    project_key: &str,
    offset: u64,
    limit: u64,
) -> Result<Vec<TimelineRow>, DispatchError> {
    let sql = format!(
        "SELECT * FROM ({SQL_DISPATCH_AND_TASK_RECORDS}) ORDER BY created_at DESC, ord DESC LIMIT ?2 OFFSET ?3"
    );
    let mut statement = conn.prepare(&sql)?;
    let lim = i64::try_from(limit).unwrap_or(i64::MAX);
    let off = i64::try_from(offset).unwrap_or(i64::MAX);
    let rows = statement
        .query_map(params![project_key, lim, off], map_timeline_row)?
        .collect::<rusqlite::Result<Vec<_>>>()?;
    Ok(rows)
}

fn query_dispatch_window(
    conn: &Connection,
    project_key: &str,
    limit: u64,
) -> Result<Vec<TimelineRow>, DispatchError> {
    let mut statement = conn.prepare(
        "SELECT e.created_at, e.id, e.stream, e.event_type,
                COALESCE(e.slug, e.entity_id, e.id), '', '', NULL, NULL, e.seq
         FROM dispatch_events e
         WHERE e.project_key = ?1
         ORDER BY e.created_at DESC, e.seq DESC
         LIMIT ?2",
    )?;
    let lim = i64::try_from(limit).unwrap_or(i64::MAX);
    let rows = statement
        .query_map(params![project_key, lim], map_timeline_row)?
        .collect::<rusqlite::Result<Vec<_>>>()?;
    Ok(rows)
}

fn query_task_records_window(
    conn: &Connection,
    project_key: &str,
    limit: u64,
) -> Result<Vec<TimelineRow>, DispatchError> {
    let mut statement = conn.prepare(
        "SELECT r.created_at, r.id, 'task-record', r.verb, t.title, r.from_status, r.to_status, NULL, r.actor, r.rowid
         FROM task_records r
         JOIN task_tasks t ON t.id = r.task_id
         WHERE t.project_key = ?1
         ORDER BY r.created_at DESC, r.rowid DESC
         LIMIT ?2",
    )?;
    let lim = i64::try_from(limit).unwrap_or(i64::MAX);
    let rows = statement
        .query_map(params![project_key, lim], map_timeline_row)?
        .collect::<rusqlite::Result<Vec<_>>>()?;
    Ok(rows)
}

impl TimelineFilter {
    fn allows(&self, row: &TimelineRow) -> bool {
        (self.streams.is_empty() || self.streams.contains(&row.source))
            && (self.kinds.is_empty() || self.kinds.contains(&row.kind))
    }
}

fn query_two_sql_sources(
    conn: &Connection,
    project_key: &str,
) -> Result<Vec<TimelineRow>, DispatchError> {
    let mut statement = conn.prepare(SQL_DISPATCH_AND_TASK_RECORDS)?;
    let rows = statement
        .query_map(params![project_key], map_timeline_row)?
        .collect::<rusqlite::Result<Vec<_>>>()?;
    Ok(rows)
}

fn map_timeline_row(row: &rusqlite::Row<'_>) -> rusqlite::Result<TimelineRow> {
    let stream_label: String = row.get(2)?;
    let source = match stream_label.as_str() {
        "task-record" => TimelineStream::TaskRecord,
        _ => TimelineStream::Dispatch,
    };
    let from_status: Option<String> = row.get(5)?;
    let to_status: Option<String> = row.get(6)?;
    let kind = kind_from_statuses(
        &row.get::<_, String>(3)?,
        from_status.as_deref().unwrap_or(""),
        to_status.as_deref().unwrap_or(""),
    );
    Ok(TimelineRow {
        created_at: row.get(0)?,
        id: row.get(1)?,
        ord: row
            .get::<_, i64>(9)
            .map_or(0, |raw| u64::try_from(raw).unwrap_or(0)),
        source,
        stream_label,
        kind,
        title: row.get(4)?,
        ref_path: row.get(7)?,
        actor: row.get(8)?,
    })
}

fn spec_source_rows(
    transitions: &[ProjectTransitionRow],
) -> impl Iterator<Item = TimelineRow> + '_ {
    transitions
        .iter()
        .enumerate()
        .map(|(index, t)| TimelineRow {
            created_at: t.created_at.clone(),
            id: t.id.clone(),
            ord: u64::try_from(transitions.len() - 1 - index).unwrap_or(0),
            source: TimelineStream::SpecTransition,
            stream_label: "spec".to_owned(),
            kind: format!("{}→{}", dash_if_blank(&t.from_status), t.to_status),
            title: t.title.clone(),
            ref_path: None,
            actor: None,
        })
}

fn kind_from_statuses(kind_base: &str, from_status: &str, to_status: &str) -> String {
    if from_status.is_empty() && to_status.is_empty() {
        kind_base.to_owned()
    } else {
        format!("{kind_base}:{}→{}", dash_if_blank(from_status), to_status)
    }
}

fn dash_if_blank(status: &str) -> &str {
    if status.is_empty() { "-" } else { status }
}

fn newest_first(a: &TimelineRow, b: &TimelineRow) -> std::cmp::Ordering {
    b.created_at
        .cmp(&a.created_at)
        .then_with(|| b.ord.cmp(&a.ord))
}

/// 分页窗口与 bug-ledger `page_window` 同口径：offset 夹到 [0, total]，limit 截到余量，超界 = 空页。
fn page(rows: Vec<TimelineRow>, offset: u64, limit: u64) -> TimelinePage {
    let total = rows.len() as u64;
    let start = offset.min(total);
    let count = limit.min(total - start);
    let rows = rows
        .into_iter()
        .skip(usize::try_from(start).unwrap_or(usize::MAX))
        .take(usize::try_from(count).unwrap_or(usize::MAX))
        .collect();
    TimelinePage { rows, total }
}
