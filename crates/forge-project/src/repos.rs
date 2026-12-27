use rusqlite::types::{Type, Value};
use rusqlite::{Connection, OptionalExtension, params, params_from_iter};
use uuid::Uuid;

use crate::filter::ListSort;

macro_rules! bug_columns {
    () => {
        "id, project_key, summary, bug_desc, trigger_desc, expected, actual, \
         suspected, error_type, bug_status, commit_hash, worktree, branch, unresolved_reason, \
         fix_approach, close_kind, close_reason, duplicate_of, source_task_id, recurrence_of, \
         container_slug, report_session_id, fix_session_id, fixer, reporter, created_at, updated_at"
    };
}

const BUG_COLUMNS: &str = bug_columns!();

pub const LIST_BUGS_SQL: &str = concat!(
    "SELECT ",
    bug_columns!(),
    " FROM project_bugs WHERE project_key = ?1"
);

pub const ALL_BUG_STATUSES: [BugStatus; 4] = [
    BugStatus::Open,
    BugStatus::Fixed,
    BugStatus::Unresolved,
    BugStatus::Closed,
];

#[must_use]
pub fn list_bugs_sql(statuses: &[BugStatus]) -> String {
    let selected: &[BugStatus] = if statuses.is_empty() {
        &ALL_BUG_STATUSES
    } else {
        statuses
    };
    let placeholders = selected.iter().map(|_| "?").collect::<Vec<_>>().join(", ");
    format!(
        "SELECT {BUG_COLUMNS} FROM project_bugs \
         WHERE project_key = ?1 AND bug_status IN ({placeholders})"
    )
}

pub const LIST_REVISIONS_SQL: &str = "SELECT bug_id, revised_at, revision_seq, fields_changed_json, note, session_id \
     FROM project_bug_revisions WHERE bug_id = ?1 ORDER BY revision_seq ASC";

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum BugStatus {
    Open,
    Fixed,
    Unresolved,
    Closed,
}

impl BugStatus {
    #[must_use]
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Open => "open",
            Self::Fixed => "fixed",
            Self::Unresolved => "unresolved",
            Self::Closed => "closed",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CloseKind {
    NotABug,
    Duplicate,
    WontFix,
}

impl CloseKind {
    #[must_use]
    pub fn as_str(self) -> &'static str {
        match self {
            Self::NotABug => "not-a-bug",
            Self::Duplicate => "duplicate",
            Self::WontFix => "wont-fix",
        }
    }
}

#[derive(Debug, Clone)]
pub struct BugRow {
    pub id: String,
    pub project_key: String,
    pub summary: String,
    pub bug_desc: String,
    pub trigger_desc: String,
    pub expected: String,
    pub actual: String,
    pub suspected: Option<String>,
    pub error_type: Option<String>,
    pub bug_status: BugStatus,
    pub commit_hash: Option<String>,
    pub worktree: Option<String>,
    pub branch: Option<String>,
    pub unresolved_reason: Option<String>,
    pub fix_approach: Option<String>,
    pub close_kind: Option<CloseKind>,
    pub close_reason: Option<String>,
    pub duplicate_of: Option<String>,
    pub source_task_id: Option<String>,
    pub recurrence_of: Option<String>,
    pub container_slug: Option<String>,
    pub report_session_id: Option<String>,
    pub fix_session_id: Option<String>,
    pub fixer: Option<String>,
    pub reporter: String,
    pub created_at: String,
    pub updated_at: String,
}

#[derive(Debug, Clone)]
pub struct BugRevisionRow {
    pub bug_id: String,
    pub revised_at: String,
    pub revision_seq: i64,
    pub fields_changed_json: String,
    pub note: String,
    pub session_id: Option<String>,
}

#[derive(Debug, Clone)]
pub struct ProjectRow {
    pub id: String,
    pub project_key: String,
    pub title: String,
    pub forge_dir: String,
    pub forge_dir_external: bool,
    pub worktree_dir: String,
    pub sort_order: Option<i64>,
    pub archived: bool,
    pub created_at: String,
    pub updated_at: String,
}

pub(crate) fn project_exists(conn: &Connection, project_key: &str) -> rusqlite::Result<bool> {
    conn.query_row(
        "SELECT 1 FROM project_projects WHERE project_key = ?1",
        params![project_key],
        |_| Ok(()),
    )
    .optional()
    .map(|found| found.is_some())
}

/// 与 Studio 添加项目同表；`INSERT OR IGNORE` 让并发登记与重复调用都只留一行。
pub(crate) fn ensure_project(
    conn: &Connection,
    project_key: &str,
    registration: &crate::service::ProjectRegistration,
    now: &str,
) -> rusqlite::Result<()> {
    conn.execute(
        "INSERT OR IGNORE INTO project_projects (id, project_key, title, forge_dir, forge_dir_external, worktree_dir, archived, created_at, updated_at)
         VALUES (?1, ?2, ?3, ?4, 0, ?5, 0, ?6, ?6)",
        params![
            Uuid::new_v4().to_string(),
            project_key,
            registration.title,
            registration.forge_dir,
            registration.worktree_dir,
            now,
        ],
    )?;
    Ok(())
}

pub(crate) fn insert_bug(conn: &Connection, bug: &BugRow) -> rusqlite::Result<()> {
    conn.execute(
        "INSERT INTO project_bugs (
        id, project_key, summary, bug_desc, trigger_desc, expected, actual,
        suspected, error_type, bug_status, commit_hash, worktree, branch,
        unresolved_reason, fix_approach, close_kind, close_reason, duplicate_of,
        source_task_id, recurrence_of, container_slug, report_session_id,
        fix_session_id, fixer, reporter, created_at, updated_at
    ) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12, ?13, ?14, ?15, ?16, ?17, ?18, ?19, ?20, ?21, ?22, ?23, ?24, ?25, ?26, ?27)",
        params![
            bug.id,
            bug.project_key,
            bug.summary,
            bug.bug_desc,
            bug.trigger_desc,
            bug.expected,
            bug.actual,
            bug.suspected,
            bug.error_type,
            bug.bug_status.as_str(),
            bug.commit_hash,
            bug.worktree,
            bug.branch,
            bug.unresolved_reason,
            bug.fix_approach,
            bug.close_kind.map(CloseKind::as_str),
            bug.close_reason,
            bug.duplicate_of,
            bug.source_task_id,
            bug.recurrence_of,
            bug.container_slug,
            bug.report_session_id,
            bug.fix_session_id,
            bug.fixer,
            bug.reporter,
            bug.created_at,
            bug.updated_at,
        ],
    )
    .map(|_| ())
}

pub(crate) fn get_bug(
    conn: &Connection,
    project_key: &str,
    bug_id: &str,
) -> rusqlite::Result<Option<BugRow>> {
    let sql = format!("SELECT {BUG_COLUMNS} FROM project_bugs WHERE id = ?1 AND project_key = ?2");
    conn.query_row(&sql, params![bug_id, project_key], bug_row_from)
        .optional()
}

pub(crate) fn get_bug_by_id(conn: &Connection, bug_id: &str) -> rusqlite::Result<Option<BugRow>> {
    let sql = format!("SELECT {BUG_COLUMNS} FROM project_bugs WHERE id = ?1");
    conn.query_row(&sql, params![bug_id], bug_row_from)
        .optional()
}

pub(crate) fn list_bugs_by_project(
    conn: &Connection,
    project_key: &str,
) -> rusqlite::Result<Vec<BugRow>> {
    let mut statement = conn.prepare(LIST_BUGS_SQL)?;
    let rows = statement.query_map(params![project_key], bug_row_from)?;
    rows.collect()
}

/// bug 读面筛选谓词的单一来源：筛选、排序、分页与聚合全部下推 SQL。
#[derive(Debug)]
pub struct BugReadFilter<'a> {
    pub project_key: &'a str,
    pub statuses: &'a [BugStatus],
    pub search: Option<&'a str>,
    pub error_types: &'a [String],
    pub recurrence_only: Option<bool>,
}

const BUG_SEARCH_COLUMNS: [&str; 12] = [
    "id",
    "summary",
    "bug_desc",
    "trigger_desc",
    "expected",
    "actual",
    "bug_status",
    "suspected",
    "error_type",
    "commit_hash",
    "close_reason",
    "duplicate_of",
];

impl BugReadFilter<'_> {
    fn where_clause(&self) -> (String, Vec<String>) {
        let mut clauses = vec![String::from("project_key = ?")];
        let mut binds = vec![self.project_key.to_owned()];

        let selected: &[BugStatus] = if self.statuses.is_empty() {
            &ALL_BUG_STATUSES
        } else {
            self.statuses
        };
        clauses.push(format!(
            "bug_status IN ({})",
            in_placeholders(selected.len())
        ));
        binds.extend(selected.iter().map(|status| status.as_str().to_owned()));

        if !self.error_types.is_empty() {
            clauses.push(format!(
                "error_type IN ({})",
                in_placeholders(self.error_types.len())
            ));
            binds.extend(self.error_types.iter().cloned());
        }

        match self.recurrence_only {
            Some(true) => clauses.push(String::from("recurrence_of IS NOT NULL")),
            Some(false) => clauses.push(String::from("recurrence_of IS NULL")),
            None => {}
        }

        if let Some(needle) = self.search.map(str::trim).filter(|term| !term.is_empty()) {
            let columns = BUG_SEARCH_COLUMNS.join(" LIKE lower_unicode(?) ESCAPE '\\' OR ");
            clauses.push(format!("({columns} LIKE lower_unicode(?) ESCAPE '\\')"));
            let wrapped = format!("%{}%", like_literal(needle));
            binds.extend(std::iter::repeat_n(wrapped, BUG_SEARCH_COLUMNS.len()));
        }

        (format!("WHERE {}", clauses.join(" AND ")), binds)
    }
}

fn in_placeholders(count: usize) -> String {
    std::iter::repeat_n("?", count)
        .collect::<Vec<_>>()
        .join(", ")
}

const LIKE_ESCAPE: char = '\\';

// Root cause: SQLite LIKE 把 % / _ 当通配符，字面检索须 ESCAPE 转义；
// 大小写折叠走 open.rs 注册的 lower_unicode（内置 lower 只折 ASCII）。
fn like_literal(needle: &str) -> String {
    needle
        .replace(LIKE_ESCAPE, "\\\\")
        .replace('%', "\\%")
        .replace('_', "\\_")
}

fn order_clause(sort: ListSort) -> &'static str {
    match sort {
        ListSort::Active => {
            "ORDER BY CASE WHEN bug_status <> 'open' THEN 1 ELSE 0 END, \
             created_at DESC, rowid DESC"
        }
        ListSort::Created => "ORDER BY created_at DESC, rowid DESC",
    }
}

#[must_use]
pub fn list_bugs_read_sql(filter: &BugReadFilter<'_>, sort: ListSort) -> (String, Vec<String>) {
    let (where_sql, binds) = filter.where_clause();
    let sql = format!(
        "SELECT {BUG_COLUMNS} FROM project_bugs {where_sql} {} LIMIT ? OFFSET ?",
        order_clause(sort)
    );
    (sql, binds)
}

#[must_use]
pub fn bug_stats_read_sql(filter: &BugReadFilter<'_>) -> (Vec<String>, Vec<Vec<String>>) {
    let (where_sql, binds) = filter.where_clause();
    let status_sql =
        format!("SELECT bug_status, COUNT(*) FROM project_bugs {where_sql} GROUP BY bug_status");
    let type_sql = format!(
        "SELECT error_type, COUNT(*), \
         SUM(CASE WHEN bug_status = 'open' THEN 1 ELSE 0 END), \
         SUM(CASE WHEN bug_status = 'fixed' THEN 1 ELSE 0 END), \
         MAX(updated_at) \
         FROM project_bugs {where_sql} AND error_type IS NOT NULL \
         GROUP BY error_type ORDER BY COUNT(*) DESC, error_type ASC"
    );
    let recurrence_sql =
        format!("SELECT COUNT(*) FROM project_bugs {where_sql} AND recurrence_of IS NOT NULL");
    (
        vec![status_sql, type_sql, recurrence_sql],
        vec![binds.clone(), binds.clone(), binds],
    )
}

fn bound_values(binds: &[String], extra: &[i64]) -> Vec<Value> {
    binds
        .iter()
        .map(|bind| Value::Text(bind.clone()))
        .chain(extra.iter().copied().map(Value::Integer))
        .collect()
}

pub(crate) fn count_bugs(conn: &Connection, filter: &BugReadFilter<'_>) -> rusqlite::Result<u64> {
    let (where_sql, binds) = filter.where_clause();
    let sql = format!("SELECT COUNT(*) FROM project_bugs {where_sql}");
    conn.query_row(&sql, params_from_iter(bound_values(&binds, &[])), |row| {
        row.get::<_, i64>(0)
    })
    .map(|count| count.max(0).cast_unsigned())
}

pub(crate) fn list_bugs_page(
    conn: &Connection,
    filter: &BugReadFilter<'_>,
    sort: ListSort,
    offset: u64,
    limit: Option<u64>,
) -> rusqlite::Result<Vec<BugRow>> {
    let (sql, binds) = list_bugs_read_sql(filter, sort);
    let window = [
        limit.map_or(-1, |value| i64::try_from(value).unwrap_or(i64::MAX)),
        i64::try_from(offset).unwrap_or(i64::MAX),
    ];
    let mut statement = conn.prepare(&sql)?;
    let rows = statement.query_map(
        params_from_iter(bound_values(&binds, &window)),
        bug_row_from,
    )?;
    rows.collect()
}

pub(crate) struct BugStatusCount {
    pub status: BugStatus,
    pub count: u64,
}

pub(crate) struct BugTypeCount {
    pub error_type: String,
    pub total: u64,
    pub open: u64,
    pub fixed: u64,
    pub last_seen_at: String,
}

pub(crate) struct BugStatsGrouped {
    pub by_status: Vec<BugStatusCount>,
    pub by_error_type: Vec<BugTypeCount>,
    pub recurrence: u64,
}

pub(crate) fn bug_stats_grouped(
    conn: &Connection,
    filter: &BugReadFilter<'_>,
) -> rusqlite::Result<BugStatsGrouped> {
    let (sqls, binds_per_sql) = bug_stats_read_sql(filter);
    let values_of = |index: usize| bound_values(&binds_per_sql[index], &[]);

    let mut by_status = Vec::new();
    let mut statement = conn.prepare(&sqls[0])?;
    let status_rows = statement.query_map(params_from_iter(values_of(0)), |row| {
        let status: String = row.get(0)?;
        let count: i64 = row.get(1)?;
        Ok(BugStatusCount {
            status: status_of(&status)?,
            count: count.max(0).cast_unsigned(),
        })
    })?;
    by_status.extend(status_rows.collect::<Result<Vec<_>, _>>()?);

    let mut by_error_type = Vec::new();
    let mut statement = conn.prepare(&sqls[1])?;
    let type_rows = statement.query_map(params_from_iter(values_of(1)), |row| {
        let total: i64 = row.get(1)?;
        let open: Option<i64> = row.get(2)?;
        let fixed: Option<i64> = row.get(3)?;
        Ok(BugTypeCount {
            error_type: row.get(0)?,
            total: total.max(0).cast_unsigned(),
            open: open.unwrap_or(0).max(0).cast_unsigned(),
            fixed: fixed.unwrap_or(0).max(0).cast_unsigned(),
            last_seen_at: row.get(4)?,
        })
    })?;
    by_error_type.extend(type_rows.collect::<Result<Vec<_>, _>>()?);

    let recurrence: i64 =
        conn.query_row(&sqls[2], params_from_iter(values_of(2)), |row| row.get(0))?;

    Ok(BugStatsGrouped {
        by_status,
        by_error_type,
        recurrence: recurrence.max(0).cast_unsigned(),
    })
}

pub(crate) fn list_revisions(
    conn: &Connection,
    bug_id: &str,
) -> rusqlite::Result<Vec<BugRevisionRow>> {
    let mut statement = conn.prepare(LIST_REVISIONS_SQL)?;
    let rows = statement.query_map(params![bug_id], revision_row_from)?;
    rows.collect()
}

pub(crate) fn update_bug_if_open(conn: &Connection, bug: &BugRow) -> rusqlite::Result<usize> {
    conn.execute(
        "UPDATE project_bugs SET
        summary = ?3, bug_desc = ?4, trigger_desc = ?5, expected = ?6,
        actual = ?7, suspected = ?8, error_type = ?9, recurrence_of = ?10,
        updated_at = ?11
    WHERE id = ?1 AND project_key = ?2 AND bug_status = 'open'",
        params![
            bug.id,
            bug.project_key,
            bug.summary,
            bug.bug_desc,
            bug.trigger_desc,
            bug.expected,
            bug.actual,
            bug.suspected,
            bug.error_type,
            bug.recurrence_of,
            bug.updated_at,
        ],
    )
}

pub(crate) struct ResolveWrite<'a> {
    pub bug_id: &'a str,
    pub project_key: &'a str,
    pub status: BugStatus,
    pub commit_hash: Option<&'a str>,
    pub worktree: Option<&'a str>,
    pub branch: Option<&'a str>,
    pub unresolved_reason: Option<&'a str>,
    pub fix_approach: Option<&'a str>,
    pub close_kind: Option<CloseKind>,
    pub close_reason: Option<&'a str>,
    pub duplicate_of: Option<&'a str>,
    pub fixer: Option<&'a str>,
    pub fix_session_id: Option<&'a str>,
    pub updated_at: &'a str,
}

pub(crate) fn resolve_bug_if_open(
    conn: &Connection,
    write: &ResolveWrite<'_>,
) -> rusqlite::Result<usize> {
    conn.execute(
        "UPDATE project_bugs SET
        bug_status = ?3, commit_hash = ?4, worktree = ?5, branch = ?6,
        unresolved_reason = ?7, fix_approach = ?8,
        close_kind = ?9, close_reason = ?10, duplicate_of = ?11,
        fix_session_id = ?12, fixer = ?13, updated_at = ?14
    WHERE id = ?1 AND project_key = ?2 AND bug_status = 'open'",
        params![
            write.bug_id,
            write.project_key,
            write.status.as_str(),
            write.commit_hash,
            write.worktree,
            write.branch,
            write.unresolved_reason,
            write.fix_approach,
            write.close_kind.map(CloseKind::as_str),
            write.close_reason,
            write.duplicate_of,
            write.fix_session_id,
            write.fixer,
            write.updated_at,
        ],
    )
}

pub(crate) fn insert_revision(
    conn: &Connection,
    revision: &BugRevisionRow,
) -> rusqlite::Result<()> {
    conn.execute(
        "INSERT INTO project_bug_revisions (bug_id, revised_at, revision_seq, fields_changed_json, note, session_id)
        VALUES (?1, ?2, ?3, ?4, ?5, ?6)",
        params![
            revision.bug_id,
            revision.revised_at,
            revision.revision_seq,
            revision.fields_changed_json,
            revision.note,
            revision.session_id,
        ],
    )
    .map(|_| ())
}

pub(crate) fn next_revision_seq(conn: &Connection, bug_id: &str) -> rusqlite::Result<i64> {
    conn.query_row(
        "SELECT COALESCE(MAX(revision_seq), 0) + 1 FROM project_bug_revisions WHERE bug_id = ?1",
        params![bug_id],
        |row| row.get(0),
    )
}

fn revision_row_from(row: &rusqlite::Row<'_>) -> rusqlite::Result<BugRevisionRow> {
    Ok(BugRevisionRow {
        bug_id: row.get("bug_id")?,
        revised_at: row.get("revised_at")?,
        revision_seq: row.get("revision_seq")?,
        fields_changed_json: row.get("fields_changed_json")?,
        note: row.get("note")?,
        session_id: row.get("session_id")?,
    })
}

fn bug_row_from(row: &rusqlite::Row<'_>) -> rusqlite::Result<BugRow> {
    let status: String = row.get("bug_status")?;
    let close_kind: Option<String> = row.get("close_kind")?;
    Ok(BugRow {
        id: row.get("id")?,
        project_key: row.get("project_key")?,
        summary: row.get("summary")?,
        bug_desc: row.get("bug_desc")?,
        trigger_desc: row.get("trigger_desc")?,
        expected: row.get("expected")?,
        actual: row.get("actual")?,
        suspected: row.get("suspected")?,
        error_type: row.get("error_type")?,
        bug_status: status_of(&status)?,
        commit_hash: row.get("commit_hash")?,
        worktree: row.get("worktree")?,
        branch: row.get("branch")?,
        unresolved_reason: row.get("unresolved_reason")?,
        fix_approach: row.get("fix_approach")?,
        close_kind: close_kind.as_deref().map(kind_of).transpose()?,
        close_reason: row.get("close_reason")?,
        duplicate_of: row.get("duplicate_of")?,
        source_task_id: row.get("source_task_id")?,
        recurrence_of: row.get("recurrence_of")?,
        container_slug: row.get("container_slug")?,
        report_session_id: row.get("report_session_id")?,
        fix_session_id: row.get("fix_session_id")?,
        fixer: row.get("fixer")?,
        reporter: row.get("reporter")?,
        created_at: row.get("created_at")?,
        updated_at: row.get("updated_at")?,
    })
}

fn status_of(value: &str) -> rusqlite::Result<BugStatus> {
    match value {
        "open" => Ok(BugStatus::Open),
        "fixed" => Ok(BugStatus::Fixed),
        "unresolved" => Ok(BugStatus::Unresolved),
        "closed" => Ok(BugStatus::Closed),
        other => Err(rusqlite::Error::InvalidColumnType(
            0,
            other.to_owned(),
            Type::Text,
        )),
    }
}

fn kind_of(value: &str) -> rusqlite::Result<CloseKind> {
    match value {
        "not-a-bug" => Ok(CloseKind::NotABug),
        "duplicate" => Ok(CloseKind::Duplicate),
        "wont-fix" => Ok(CloseKind::WontFix),
        other => Err(rusqlite::Error::InvalidColumnType(
            0,
            other.to_owned(),
            Type::Text,
        )),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn bug_search_includes_id_commit_hash_and_trailing_escape() {
        let filter = BugReadFilter {
            project_key: "proj",
            statuses: &[],
            search: Some("abc%123"),
            error_types: &[],
            recurrence_only: None,
        };
        let (where_sql, binds) = filter.where_clause();
        assert!(where_sql.contains("id LIKE lower_unicode(?) ESCAPE '\\'"));
        assert!(where_sql.contains("commit_hash LIKE lower_unicode(?) ESCAPE '\\'"));
        assert!(where_sql.contains("duplicate_of LIKE lower_unicode(?) ESCAPE '\\')"));
        assert_eq!(
            binds.iter().filter(|b| b.as_str() == "%abc\\%123%").count(),
            BUG_SEARCH_COLUMNS.len()
        );
    }
}
