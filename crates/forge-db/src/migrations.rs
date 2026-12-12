//! 迁移类型与机制表：`schema_meta`、`migration_digests` 的建表与分域形状升级。

use std::time::{SystemTime, UNIX_EPOCH};

use rusqlite::{Connection, params};

use crate::digest::digest_of;
use crate::errors::OpenError;

/// 一版迁移：版本号与该版全部 SQL 语句（纯文本，按序执行）。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Migration {
    /// 迁移版本号。
    pub version: u32,
    /// 该版依序执行的全部语句。
    pub statements: Vec<String>,
}

const SCHEMA_META_DDL: &str = "CREATE TABLE schema_meta (
    domain     TEXT NOT NULL,
    version    INTEGER NOT NULL,
    applied_at TEXT NOT NULL,
    PRIMARY KEY (domain, version)
)";

const MIGRATION_DIGESTS_DDL: &str = "CREATE TABLE migration_digests (
    domain  TEXT NOT NULL,
    version INTEGER NOT NULL,
    digest  TEXT NOT NULL,
    PRIMARY KEY (domain, version)
)";

/// 确保两张机制表处于分域形状：
/// 缺表直接建；缺 `domain` 列的旧形状表整表重建，存量行以 `domain = ''` 保留；
/// 分域形状下仍存留的空域旧行写一行警告到标准错误，照常打开。
pub(crate) fn ensure_mechanism_tables(conn: &Connection) -> Result<(), OpenError> {
    ensure_domain_shape(conn, "schema_meta", "applied_at", SCHEMA_META_DDL)?;
    ensure_domain_shape(conn, "migration_digests", "digest", MIGRATION_DIGESTS_DDL)?;
    warn_empty_domain_rows(conn)?;
    Ok(())
}

/// 读本域当前版本：无 `schema_meta` 表或本域无行视作 0；只读本域行，空域行不参与。
pub(crate) fn read_current_version(conn: &Connection, domain: &str) -> Result<u32, OpenError> {
    if !table_exists(conn, "schema_meta")? {
        return Ok(0);
    }
    let version: Option<u32> = conn.query_row(
        "SELECT MAX(version) FROM schema_meta WHERE domain = ?1",
        params![domain],
        |row| row.get(0),
    )?;
    Ok(version.unwrap_or(0))
}

/// 单事务原子应用一条迁移：
/// `BEGIN IMMEDIATE` 开启，进事务后先重读版本（已达目标版本即跳过全部语句），
/// 事务开头 `PRAGMA defer_foreign_keys = ON`（表重建期间允许外键暂态悬空，COMMIT 时统一校验），
/// 语句依序执行后同事务写版本行与指纹行，任一步失败整体回滚。
pub(crate) fn apply_migration(
    conn: &Connection,
    migration: &Migration,
    domain: &str,
) -> Result<(), OpenError> {
    conn.execute_batch("BEGIN IMMEDIATE")?;
    match migration_in_transaction(conn, migration, domain) {
        Ok(()) => conn.execute_batch("COMMIT")?,
        Err(e) => {
            let _ = conn.execute_batch("ROLLBACK");
            return Err(e);
        }
    }
    Ok(())
}

fn migration_in_transaction(
    conn: &Connection,
    migration: &Migration,
    domain: &str,
) -> Result<(), OpenError> {
    if read_current_version(conn, domain)? >= migration.version {
        return Ok(());
    }
    conn.execute_batch("PRAGMA defer_foreign_keys = ON")?;
    for statement in &migration.statements {
        conn.execute_batch(statement)?;
    }
    conn.execute(
        "INSERT INTO schema_meta (domain, version, applied_at) VALUES (?1, ?2, ?3)",
        params![domain, migration.version, utc_now_iso()],
    )?;
    conn.execute(
        "INSERT INTO migration_digests (domain, version, digest) VALUES (?1, ?2, ?3)",
        params![domain, migration.version, digest_of(&migration.statements)],
    )?;
    Ok(())
}

fn ensure_domain_shape(
    conn: &Connection,
    table: &str,
    extra_column: &str,
    ddl: &str,
) -> Result<(), OpenError> {
    if !table_exists(conn, table)? {
        conn.execute_batch(ddl)?;
        return Ok(());
    }
    if column_names(conn, table)?.iter().any(|c| c == "domain") {
        return Ok(());
    }
    let upgraded = format!("{table}_domain_upgrade");
    conn.execute_batch(&format!(
        "ALTER TABLE {table} RENAME TO {upgraded};
         {ddl};
         INSERT INTO {table} (domain, version, {extra_column})
             SELECT '', version, {extra_column} FROM {upgraded};
         DROP TABLE {upgraded};"
    ))?;
    warn_legacy_shape(table);
    Ok(())
}

fn table_exists(conn: &Connection, table: &str) -> Result<bool, OpenError> {
    match conn.query_row(
        "SELECT 1 FROM sqlite_master WHERE type = 'table' AND name = ?1",
        params![table],
        |_| Ok(()),
    ) {
        Ok(()) => Ok(true),
        Err(rusqlite::Error::QueryReturnedNoRows) => Ok(false),
        Err(e) => Err(e.into()),
    }
}

fn column_names(conn: &Connection, table: &str) -> Result<Vec<String>, OpenError> {
    let mut stmt = conn.prepare(&format!("PRAGMA table_info('{table}')"))?;
    let columns = stmt.query_map([], |row| row.get::<_, String>(1))?;
    columns.collect::<Result<Vec<_>, _>>().map_err(Into::into)
}

fn warn_empty_domain_rows(conn: &Connection) -> Result<(), OpenError> {
    for table in ["schema_meta", "migration_digests"] {
        let count: i64 = conn.query_row(
            &format!("SELECT COUNT(*) FROM {table} WHERE domain = ''"),
            [],
            |row| row.get(0),
        )?;
        if count > 0 {
            warn_legacy_rows(table, count);
        }
    }
    Ok(())
}

#[expect(clippy::print_stderr, reason = "警告口径：标准错误每事件一行")]
fn warn_legacy_shape(table: &str) {
    eprintln!("[forge-db] {table} 缺 domain 列的旧形状表已改造为分域形状，存量行归入空域名");
}

#[expect(clippy::print_stderr, reason = "警告口径：标准错误每事件一行")]
fn warn_legacy_rows(table: &str, count: i64) {
    eprintln!(
        "[forge-db] {table} 存在 {count} 行空域名的旧形状行，版本门与指纹校验不判读空域行，照常打开"
    );
}

/// 当前 UTC 时刻的 ISO 8601 文本，作 `applied_at`。
fn utc_now_iso() -> String {
    let secs = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |d| d.as_secs());
    let days = i64::try_from(secs / 86_400).unwrap_or_default();
    let rem = secs % 86_400;
    let (year, month, day) = civil_from_days(days);
    format!(
        "{year:04}-{month:02}-{day:02}T{h:02}:{m:02}:{s:02}Z",
        h = rem / 3_600,
        m = (rem % 3_600) / 60,
        s = rem % 60
    )
}

/// 自 1970-01-01 起的天数转公历日期（民用历算法）。
fn civil_from_days(days: i64) -> (i64, u32, u32) {
    let z = days + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z.rem_euclid(146_097);
    let yoe = (doe - doe / 1_460 + doe / 36_524 - doe / 146_096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let day = doy - (153 * mp + 2) / 5 + 1;
    let month = if mp < 10 { mp + 3 } else { mp - 9 };
    let year = yoe + era * 400 + i64::from(month <= 2);
    (
        year,
        u32::try_from(month).unwrap_or(1),
        u32::try_from(day).unwrap_or(1),
    )
}

#[cfg(test)]
mod tests {
    use rusqlite::Connection;

    use super::{Migration, apply_migration, ensure_mechanism_tables, read_current_version};

    #[test]
    fn missing_tables_are_created_in_domain_shape() {
        let conn = Connection::open_in_memory().unwrap();
        ensure_mechanism_tables(&conn).unwrap();
        for table in ["schema_meta", "migration_digests"] {
            let columns: Vec<String> = {
                let mut stmt = conn
                    .prepare(&format!("SELECT name FROM pragma_table_info('{table}')"))
                    .unwrap();
                stmt.query_map([], |row| row.get(0))
                    .unwrap()
                    .map(|r| r.unwrap())
                    .collect()
            };
            assert!(
                columns.iter().any(|c| c == "domain"),
                "{table} 缺 domain 列"
            );
        }
        assert_eq!(read_current_version(&conn, "spec").unwrap(), 0);
    }

    #[test]
    fn legacy_shape_tables_are_rebuilt_with_empty_domain_rows() {
        let conn = Connection::open_in_memory().unwrap();
        conn.execute_batch(
            "CREATE TABLE schema_meta (
                version INTEGER PRIMARY KEY,
                applied_at TEXT NOT NULL
            );
            CREATE TABLE migration_digests (
                version INTEGER PRIMARY KEY,
                digest TEXT NOT NULL
            );
            INSERT INTO schema_meta (version, applied_at) VALUES (1, 't0'), (2, 't1');
            INSERT INTO migration_digests (version, digest) VALUES (1, 'd1');",
        )
        .unwrap();
        ensure_mechanism_tables(&conn).unwrap();
        let rows: Vec<(String, i64)> = {
            let mut stmt = conn
                .prepare("SELECT domain, version FROM schema_meta ORDER BY version")
                .unwrap();
            stmt.query_map([], |row| Ok((row.get(0)?, row.get(1)?)))
                .unwrap()
                .map(|r| r.unwrap())
                .collect()
        };
        assert_eq!(rows, vec![(String::new(), 1), (String::new(), 2)]);
        let digests: Vec<(String, i64)> = {
            let mut stmt = conn
                .prepare("SELECT domain, version FROM migration_digests")
                .unwrap();
            stmt.query_map([], |row| Ok((row.get(0)?, row.get(1)?)))
                .unwrap()
                .map(|r| r.unwrap())
                .collect()
        };
        assert_eq!(digests, vec![(String::new(), 1)]);
    }

    #[test]
    fn domain_scoped_version_read_ignores_other_domains() {
        let conn = Connection::open_in_memory().unwrap();
        ensure_mechanism_tables(&conn).unwrap();
        conn.execute_batch(
            "INSERT INTO schema_meta (domain, version, applied_at) VALUES ('task', 5, 't');
             INSERT INTO schema_meta (domain, version, applied_at) VALUES ('spec', 2, 't');",
        )
        .unwrap();
        assert_eq!(read_current_version(&conn, "spec").unwrap(), 2);
        assert_eq!(read_current_version(&conn, "task").unwrap(), 5);
    }

    #[test]
    fn deferred_foreign_keys_allow_transient_dangling_within_migration() {
        let conn = Connection::open_in_memory().unwrap();
        ensure_mechanism_tables(&conn).unwrap();
        conn.execute_batch("PRAGMA foreign_keys = ON").unwrap();
        let migration = Migration {
            version: 1,
            statements: vec![
                "CREATE TABLE parent (id INTEGER PRIMARY KEY);".to_owned(),
                "CREATE TABLE child (id INTEGER PRIMARY KEY, pid INTEGER NOT NULL REFERENCES parent(id));"
                    .to_owned(),
                "INSERT INTO child (id, pid) VALUES (1, 7);".to_owned(),
                "INSERT INTO parent (id) VALUES (7);".to_owned(),
            ],
        };
        apply_migration(&conn, &migration, "spec").unwrap();
        let child_rows: i64 = conn
            .query_row("SELECT COUNT(*) FROM child", [], |row| row.get(0))
            .unwrap();
        assert_eq!(child_rows, 1);
        assert_eq!(read_current_version(&conn, "spec").unwrap(), 1);
    }

    #[test]
    fn failed_migration_rolls_back_completely() {
        let conn = Connection::open_in_memory().unwrap();
        ensure_mechanism_tables(&conn).unwrap();
        let migration = Migration {
            version: 1,
            statements: vec![
                "CREATE TABLE t (x TEXT);".to_owned(),
                "THIS IS NOT SQL;".to_owned(),
            ],
        };
        let err =
            apply_migration(&conn, &migration, "spec").expect_err("非法 SQL 迁移必须失败并回滚");
        assert!(
            matches!(err, crate::errors::OpenError::Sqlite(_)),
            "应返回 OpenError::Sqlite，实际：{err:?}"
        );
        let rows: i64 = conn
            .query_row(
                "SELECT COUNT(*) FROM schema_meta WHERE domain = 'spec'",
                [],
                |row| row.get(0),
            )
            .unwrap();
        assert_eq!(rows, 0);
        let table_count: i64 = conn
            .query_row(
                "SELECT COUNT(*) FROM sqlite_master WHERE name = 't'",
                [],
                |row| row.get(0),
            )
            .unwrap();
        assert_eq!(table_count, 0);
    }

    #[test]
    fn applied_at_is_utc_iso8601() {
        let conn = Connection::open_in_memory().unwrap();
        ensure_mechanism_tables(&conn).unwrap();
        let migration = Migration {
            version: 1,
            statements: vec!["CREATE TABLE t (x TEXT);".to_owned()],
        };
        apply_migration(&conn, &migration, "spec").unwrap();
        let applied_at: String = conn
            .query_row(
                "SELECT applied_at FROM schema_meta WHERE domain = 'spec' AND version = 1",
                [],
                |row| row.get(0),
            )
            .unwrap();
        let date = &applied_at[..10];
        let (y, m, d): (i64, i64, i64) = {
            let parts: Vec<i64> = date.split('-').map(|p| p.parse().unwrap()).collect();
            (parts[0], parts[1], parts[2])
        };
        assert!((2020..2100).contains(&y), "年份异常: {applied_at}");
        assert!((1..=12).contains(&m) && (1..=31).contains(&d));
        assert!(applied_at.ends_with('Z') && applied_at.len() == 20);
    }
}
