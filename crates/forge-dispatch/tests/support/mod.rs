#![allow(dead_code, reason = "共用支撑模块，各测试按需取用")]

use std::path::Path;

use chrono::{DateTime, Utc};
use forge_db::open_database;

pub(crate) const PROJECT_KEY: &str = "test-project";

pub(crate) const FIXED_NOW: &str = "2026-06-01T08:30:00.000Z";

pub(crate) struct FixedClock(pub(crate) DateTime<Utc>);

impl forge_infra::ports::Clock for FixedClock {
    fn now(&self) -> DateTime<Utc> {
        self.0
    }
}

#[cfg(test)]
pub(crate) fn fixed_clock() -> FixedClock {
    FixedClock(
        DateTime::parse_from_rfc3339(FIXED_NOW)
            .expect("fixed instant")
            .with_timezone(&Utc),
    )
}

#[cfg(test)]
pub(crate) fn open_dispatch_db(file: &Path) -> rusqlite::Connection {
    open_database(
        file,
        forge_dispatch::migrations::STUDIO_DOMAIN,
        &forge_dispatch::migrations::dispatch_migrations(),
        "2026-01-01",
    )
    .expect("open dispatch db")
}

/// spec + task-loop + forge-studio 三域同链开库；测试内 lock 后使用，shared 须在作用域内存活。
#[cfg(test)]
pub(crate) fn open_forge_db(file: &Path) -> forge_db::SharedConn {
    let spec_migrations = forge_spec::migrations::spec_migrations();
    let task_migrations = forge_task::migrations::task_migrations();
    let dispatch_migrations = forge_dispatch::migrations::dispatch_migrations();
    forge_db::open_shared(
        file,
        &[
            (
                forge_spec::migrations::SPEC_DOMAIN,
                spec_migrations.as_slice(),
            ),
            (
                forge_task::migrations::TASK_DOMAIN,
                task_migrations.as_slice(),
            ),
            (
                forge_dispatch::migrations::STUDIO_DOMAIN,
                dispatch_migrations.as_slice(),
            ),
        ],
        "2026-01-01",
    )
    .expect("open forge db")
}

#[cfg(test)]
pub(crate) fn scalar_i64(conn: &rusqlite::Connection, sql: &str) -> i64 {
    conn.query_row(sql, [], |row| row.get(0))
        .expect("scalar query")
}

#[cfg(test)]
pub(crate) fn string_rows(conn: &rusqlite::Connection, sql: &str) -> Vec<String> {
    let mut statement = conn.prepare(sql).expect("prepare names");
    let rows = statement
        .query_map([], |row| row.get::<_, String>(0))
        .expect("query names");
    rows.collect::<Result<Vec<_>, _>>().expect("name rows")
}

#[cfg(test)]
pub(crate) fn i64_rows(conn: &rusqlite::Connection, sql: &str) -> Vec<i64> {
    let mut statement = conn.prepare(sql).expect("prepare rows");
    let rows = statement
        .query_map([], |row| row.get::<_, i64>(0))
        .expect("query rows");
    rows.collect::<Result<Vec<_>, _>>().expect("integer rows")
}

/// dsh-forge@91a4736d `TASK_RECORD_VERBS` 八值内核动词表。
pub(crate) const KERNEL_TASK_VERBS: [&str; 8] = [
    "add",
    "update",
    "update-ac",
    "auto-block",
    "auto-restore",
    "claim",
    "transition",
    "submit",
];
