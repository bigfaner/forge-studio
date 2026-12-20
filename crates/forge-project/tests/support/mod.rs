#![allow(dead_code, reason = "共用支撑模块，各测试目标按需取用")]

use std::path::Path;

use forge_db::Migration;
use forge_db::digest_of;
use forge_project::migrations::PROJECT_DOMAIN;
use forge_project::migrations::open_project_db;
use forge_project::migrations::project_migrations;

pub(crate) const DIGEST_V1: &str =
    "12c2716a2f9f45efbefdc867206277351e0353324dc571afca990785762b6d6d";
pub(crate) const DIGEST_V2: &str =
    "e59bb774c1494976ed23f31cdbecdfcf08b5f7322eab2dbb5db605e001a90972";

pub(crate) const BACKUP_DATE: &str = "2026-01-01";

pub(crate) const PROJECT_TABLES: [&str; 4] = [
    "project_projects",
    "project_workspaces",
    "project_bugs",
    "project_bug_revisions",
];

pub(crate) const PROJECT_PROJECTS_COLUMNS: [&str; 10] = [
    "id",
    "project_key",
    "title",
    "forge_dir",
    "forge_dir_external",
    "worktree_dir",
    "sort_order",
    "archived",
    "created_at",
    "updated_at",
];

pub(crate) const PROJECT_WORKSPACES_COLUMNS: [&str; 7] = [
    "id",
    "project_id",
    "workspace_id",
    "ws_path",
    "member_role",
    "bound_at",
    "created_at",
];

pub(crate) const PROJECT_BUGS_COLUMNS: [&str; 27] = [
    "id",
    "project_key",
    "summary",
    "bug_desc",
    "trigger_desc",
    "expected",
    "actual",
    "suspected",
    "error_type",
    "bug_status",
    "commit_hash",
    "worktree",
    "branch",
    "unresolved_reason",
    "fix_approach",
    "close_kind",
    "close_reason",
    "duplicate_of",
    "source_task_id",
    "recurrence_of",
    "container_slug",
    "report_session_id",
    "fix_session_id",
    "fixer",
    "reporter",
    "created_at",
    "updated_at",
];

pub(crate) const PROJECT_BUG_REVISIONS_COLUMNS: [&str; 6] = [
    "bug_id",
    "revised_at",
    "revision_seq",
    "fields_changed_json",
    "note",
    "session_id",
];

#[cfg(test)]
pub(crate) fn open_project_fixture_db(
    file: &Path,
) -> Result<rusqlite::Connection, forge_project::ProjectError> {
    open_project_db(file, BACKUP_DATE)
}

#[cfg(test)]
pub(crate) fn reopen(file: &Path) -> rusqlite::Connection {
    rusqlite::Connection::open(file).expect("reopen db")
}

pub(crate) fn statement_digests(migrations: &[Migration]) -> Vec<String> {
    migrations
        .iter()
        .map(|m| digest_of(&m.statements))
        .collect()
}

#[cfg(test)]
pub(crate) fn version_rows(conn: &rusqlite::Connection, domain: &str) -> Vec<i64> {
    let mut statement = conn
        .prepare("SELECT version FROM schema_meta WHERE domain = ?1 ORDER BY version")
        .expect("prepare version rows");
    let rows = statement
        .query_map(rusqlite::params![domain], |row| row.get(0))
        .expect("query version rows");
    rows.collect::<Result<Vec<_>, _>>().expect("version rows")
}

#[cfg(test)]
pub(crate) fn digest_rows(conn: &rusqlite::Connection, domain: &str) -> Vec<(i64, String)> {
    let mut statement = conn
        .prepare("SELECT version, digest FROM migration_digests WHERE domain = ?1 ORDER BY version")
        .expect("prepare digest rows");
    let rows = statement
        .query_map(rusqlite::params![domain], |row| {
            Ok((row.get(0)?, row.get(1)?))
        })
        .expect("query digest rows");
    rows.collect::<Result<Vec<_>, _>>().expect("digest rows")
}

#[cfg(test)]
pub(crate) fn table_columns(conn: &rusqlite::Connection, table: &str) -> Vec<String> {
    let mut statement = conn
        .prepare(&format!("PRAGMA table_info({table})"))
        .expect("prepare table_info");
    let rows = statement
        .query_map([], |row| row.get::<_, String>(1))
        .expect("query table_info");
    rows.collect::<Result<Vec<_>, _>>().expect("table columns")
}

pub(crate) fn expected_digest_rows() -> Vec<(i64, String)> {
    vec![(1, DIGEST_V1.to_owned()), (2, DIGEST_V2.to_owned())]
}

pub(crate) fn expected_columns_of(table: &str) -> Vec<String> {
    let names: &[&str] = match table {
        "project_projects" => &PROJECT_PROJECTS_COLUMNS,
        "project_workspaces" => &PROJECT_WORKSPACES_COLUMNS,
        "project_bugs" => &PROJECT_BUGS_COLUMNS,
        "project_bug_revisions" => &PROJECT_BUG_REVISIONS_COLUMNS,
        other => unreachable!("unknown project table: {other}"),
    };
    names.iter().map(|name| (*name).to_owned()).collect()
}

pub(crate) fn domain_ledger_snapshot(file: &Path) -> (Vec<i64>, Vec<(i64, String)>) {
    let conn = reopen(file);
    (
        version_rows(&conn, PROJECT_DOMAIN),
        digest_rows(&conn, PROJECT_DOMAIN),
    )
}

pub(crate) fn migrations_digests() -> Vec<String> {
    statement_digests(&project_migrations())
}
