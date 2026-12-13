#![allow(dead_code, reason = "共用支撑模块，各测试目标按需取用")]

use std::path::Path;

use chrono::{DateTime, Utc};
use forge_db::Migration;
use forge_db::digest_of;
use forge_db::open_database;

pub(crate) struct FixedClock(pub(crate) DateTime<Utc>);

impl forge_infra::ports::Clock for FixedClock {
    fn now(&self) -> DateTime<Utc> {
        self.0
    }
}

pub(crate) const FIXED_NOW: &str = "2026-06-01T08:30:00.000Z";

#[cfg(test)]
pub(crate) fn fixed_clock() -> FixedClock {
    FixedClock(
        DateTime::parse_from_rfc3339(FIXED_NOW)
            .expect("fixed instant")
            .with_timezone(&Utc),
    )
}

#[cfg(test)]
pub(crate) fn open_task_db(file: &Path) -> rusqlite::Connection {
    open_database(
        file,
        forge_task::migrations::TASK_DOMAIN,
        &forge_task::migrations::task_migrations(),
        "2026-01-01",
    )
    .expect("open task db")
}

/// add_tasks 公开写径尚未交付，审计夹具先直接种一行任务供外键引用。
#[cfg(test)]
pub(crate) fn seed_task(conn: &rusqlite::Connection, task_id: &str) {
    conn.execute(
        "INSERT INTO task_tasks (id, slug, local_id, title, task_type, project_key, created_at, updated_at)
         VALUES (?1, 'audit-spec', ?3, '审计切片任务', 'coding-feature', 'test-project', ?2, ?2)",
        rusqlite::params![task_id, FIXED_NOW, task_id],
    )
    .expect("seed task row");
}

/// 经 add_tasks 公开写径种一张切片任务（依赖边同径写入）。
#[cfg(test)]
pub(crate) fn add_fixture_task(
    conn: &rusqlite::Connection,
    clock: &FixedClock,
    slug: &str,
    depends_on: &[&str],
) -> forge_task::add::AddTaskResult {
    forge_task::add::add_task(
        conn,
        clock,
        &forge_task::add::AddTaskInput {
            project_key: "test-project",
            slug,
            title: "切片任务",
            brief: Some("切片简报"),
            acceptance_criteria_json: None,
            priority: None,
            tiers_json: None,
            scope_json: None,
            context_json: None,
            depends_on,
            source_task: None,
            block_source: false,
        },
    )
    .expect("add fixture task")
}

#[cfg(test)]
pub(crate) fn status_of(conn: &rusqlite::Connection, task_id: &str) -> String {
    conn.query_row(
        "SELECT task_status FROM task_tasks WHERE id = ?1",
        rusqlite::params![task_id],
        |row| row.get(0),
    )
    .expect("seeded task row")
}

#[cfg(test)]
pub(crate) fn brief_of(conn: &rusqlite::Connection, task_id: &str) -> Option<String> {
    conn.query_row(
        "SELECT brief FROM task_tasks WHERE id = ?1",
        rusqlite::params![task_id],
        |row| row.get(0),
    )
    .expect("seeded task row")
}

#[cfg(test)]
pub(crate) fn task_count(conn: &rusqlite::Connection) -> usize {
    conn.query_row("SELECT COUNT(*) FROM task_tasks", [], |row| {
        row.get::<_, i64>(0)
    })
    .map(|count| usize::try_from(count).expect("non-negative task count"))
    .expect("count tasks")
}

#[cfg(test)]
pub(crate) fn task_record_verbs(
    conn: &rusqlite::Connection,
    task_id: &str,
) -> Vec<(String, String)> {
    let mut statement = conn
        .prepare("SELECT verb, actor FROM task_records WHERE task_id = ?1 ORDER BY created_at, id")
        .expect("prepare records");
    let rows = statement
        .query_map(rusqlite::params![task_id], |row| {
            Ok((row.get(0)?, row.get(1)?))
        })
        .expect("query records");
    rows.collect::<Result<Vec<_>, _>>().expect("record rows")
}

#[cfg(test)]
pub(crate) fn record_count(conn: &rusqlite::Connection, task_id: &str) -> usize {
    conn.query_row(
        "SELECT COUNT(*) FROM task_records WHERE task_id = ?1",
        rusqlite::params![task_id],
        |row| row.get::<_, i64>(0),
    )
    .map(|count| usize::try_from(count).expect("non-negative record count"))
    .expect("count records")
}

pub(crate) const DIGEST_V1: &str =
    "f94ba6da511fbd8ef8a44567dbacf545d4569dc0438b89ca3e28a8a5450d840c";
pub(crate) const DIGEST_V2: &str =
    "d3cffebe9436c53d58292cef6ff8bff83c9ceeec00e900a072df2c32a0b605f2";
pub(crate) const DIGEST_V3: &str =
    "ff6bc870f2fa3cd58d874d657b721d4a717405751d97723110ec9ddc4de12b3f";
pub(crate) const DIGEST_V4: &str =
    "68c7fd66d108583d096b8041bde7c3ca7a8cc6bb9cab409c152f72e089a04c6f";

pub(crate) const SIX_TABLES: [&str; 6] = [
    "task_tasks",
    "task_edges",
    "task_records",
    "task_settlements",
    "task_checkpoints",
    "task_session_links",
];

pub(crate) const APPEND_ONLY_TRIGGERS: [&str; 6] = [
    "trg_task_settlements_no_update",
    "trg_task_settlements_no_delete",
    "trg_task_checkpoints_no_update",
    "trg_task_checkpoints_no_delete",
    "trg_task_records_no_update",
    "trg_task_records_no_delete",
];

pub(crate) fn statement_digests(migrations: &[Migration]) -> Vec<String> {
    migrations
        .iter()
        .map(|m| digest_of(&m.statements))
        .collect()
}
