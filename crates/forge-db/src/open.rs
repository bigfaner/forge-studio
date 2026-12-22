use std::path::Path;
use std::sync::{
    Arc, Mutex,
    atomic::{AtomicU64, Ordering},
};
use std::time::Duration;

use rusqlite::functions::FunctionFlags;
use rusqlite::{Connection, OpenFlags, params};

use crate::digest::digest_of;
use crate::errors::OpenError;
use crate::migrations::{
    Migration, apply_migration, ensure_mechanism_tables, read_current_version,
};

pub const BUSY_TIMEOUT_MS: u64 = 5_000;

pub type SharedConn = Arc<Mutex<Connection>>;

pub fn open_database(
    file: &Path,
    domain: &str,
    migrations: &[Migration],
    backup_date: &str,
) -> Result<Connection, OpenError> {
    open_connection(file, &[(domain, migrations)], backup_date)
}

pub fn open_shared(
    file: &Path,
    domains: &[(&str, &[Migration])],
    backup_date: &str,
) -> Result<SharedConn, OpenError> {
    Ok(Arc::new(Mutex::new(open_connection(
        file,
        domains,
        backup_date,
    )?)))
}

fn open_connection(
    file: &Path,
    domains: &[(&str, &[Migration])],
    backup_date: &str,
) -> Result<Connection, OpenError> {
    let file_existed = file.exists();
    if let Some(parent) = file.parent()
        && !parent.as_os_str().is_empty()
    {
        std::fs::create_dir_all(parent)?;
    }
    let conn = Connection::open(file)?;
    register_unicode_lower(&conn)?;
    match open_steps(&conn, domains, file, backup_date, file_existed) {
        Ok(()) => Ok(conn),
        Err(e) => {
            let _ = conn.close();
            Err(e)
        }
    }
}

pub fn open_readonly(file: &Path) -> Result<Connection, OpenError> {
    let conn = Connection::open_with_flags(file, OpenFlags::SQLITE_OPEN_READ_ONLY)?;
    register_unicode_lower(&conn)?;
    Ok(conn)
}

// SQLite 内置 lower 只折 ASCII；读面（读模型门面与域 service）的 Unicode 大小
// 写折叠统一走本函数，与 Rust 侧 `to_lowercase` 语义一致。
fn register_unicode_lower(conn: &Connection) -> Result<(), OpenError> {
    conn.create_scalar_function(
        "lower_unicode",
        1,
        FunctionFlags::SQLITE_UTF8 | FunctionFlags::SQLITE_DETERMINISTIC,
        |ctx| {
            let text: Option<String> = ctx.get(0)?;
            Ok(text.map(|value| value.to_lowercase()))
        },
    )?;
    Ok(())
}

fn open_steps(
    conn: &Connection,
    domains: &[(&str, &[Migration])],
    file: &Path,
    backup_date: &str,
    file_existed: bool,
) -> Result<(), OpenError> {
    configure_connection(conn)?;
    ensure_mechanism_tables(conn)?;
    let mut pending_per_domain = Vec::with_capacity(domains.len());
    let mut max_target = 0;
    for (domain, migrations) in domains {
        let current = read_current_version(conn, domain)?;
        check_version_ceiling(current, migrations)?;
        check_digests(conn, domain, migrations, current)?;
        let pending: Vec<&Migration> = migrations.iter().filter(|m| m.version > current).collect();
        if !pending.is_empty() {
            let target_version = pending.iter().map(|m| m.version).max().unwrap_or(current);
            max_target = max_target.max(target_version);
        }
        pending_per_domain.push((*domain, pending));
    }
    if max_target > 0 && file_existed {
        backup_before_migrations(conn, file, max_target, backup_date)?;
    }
    for (domain, pending) in &pending_per_domain {
        for migration in pending {
            apply_migration(conn, migration, domain)?;
        }
    }
    Ok(())
}

fn configure_connection(conn: &Connection) -> Result<(), OpenError> {
    // SQLite PRAGMA 对不支持的配置会静默忽略，须回读断言（foreign_keys 为逐连接项）。
    conn.query_row("PRAGMA journal_mode = WAL", [], |row| {
        row.get::<_, String>(0)
    })?;
    conn.busy_timeout(Duration::from_millis(BUSY_TIMEOUT_MS))?;
    conn.execute_batch("PRAGMA foreign_keys = ON")?;
    let enabled: i64 = conn.query_row("PRAGMA foreign_keys", [], |row| row.get(0))?;
    if enabled != 1 {
        return Err(OpenError::ForeignKeysUnavailable);
    }
    let expected = i64::try_from(BUSY_TIMEOUT_MS).unwrap_or_default();
    let busy: i64 = conn.query_row("PRAGMA busy_timeout", [], |row| row.get(0))?;
    if busy != expected {
        return Err(OpenError::PragmaUnapplied {
            name: "busy_timeout",
        });
    }
    Ok(())
}

fn check_version_ceiling(current: u32, migrations: &[Migration]) -> Result<(), OpenError> {
    let max = migrations.iter().map(|m| m.version).max().unwrap_or(0);
    if current > max {
        return Err(OpenError::VersionAhead {
            found: current,
            max,
        });
    }
    Ok(())
}

fn check_digests(
    conn: &Connection,
    domain: &str,
    migrations: &[Migration],
    current: u32,
) -> Result<(), OpenError> {
    for migration in migrations.iter().filter(|m| m.version <= current) {
        let expected = digest_of(&migration.statements);
        let found: Result<String, rusqlite::Error> = conn.query_row(
            "SELECT digest FROM migration_digests WHERE domain = ?1 AND version = ?2",
            params![domain, migration.version],
            |row| row.get(0),
        );
        match found {
            Err(rusqlite::Error::QueryReturnedNoRows) => {
                backfill_digest(conn, domain, migration.version, &expected)?;
            }
            Err(e) => return Err(e.into()),
            Ok(found) if found != expected => {
                return Err(OpenError::DigestMismatch {
                    version: migration.version,
                    expected,
                    found,
                });
            }
            Ok(_) => {}
        }
    }
    Ok(())
}

fn backfill_digest(
    conn: &Connection,
    domain: &str,
    version: u32,
    digest: &str,
) -> Result<(), OpenError> {
    conn.execute(
        "INSERT INTO migration_digests (domain, version, digest) VALUES (?1, ?2, ?3)",
        params![domain, version, digest],
    )?;
    Ok(())
}

// 用 VACUUM INTO 产出含 WAL 的完整快照；落点已存在时不覆盖（先落位者赢）。
fn backup_before_migrations(
    conn: &Connection,
    file: &Path,
    target_version: u32,
    backup_date: &str,
) -> Result<(), OpenError> {
    static BACKUP_SEQ: AtomicU64 = AtomicU64::new(0);
    let backup_file = format!("{}.bak-{backup_date}-pre-v{target_version}", file.display());
    let tmp_file = format!(
        "{}.{}.{}.tmp",
        backup_file,
        std::process::id(),
        BACKUP_SEQ.fetch_add(1, Ordering::Relaxed)
    );
    let result = (|| -> Result<(), OpenError> {
        let escaped = tmp_file.replace('\'', "''");
        conn.execute_batch(&format!("VACUUM INTO '{escaped}'"))?;
        if Path::new(&backup_file).exists() {
            std::fs::remove_file(&tmp_file)?;
        } else {
            std::fs::rename(&tmp_file, &backup_file)?;
        }
        Ok(())
    })();
    if result.is_err() {
        let _ = std::fs::remove_file(&tmp_file);
    }
    result.map_err(|e| match e {
        OpenError::Sqlite(e) => OpenError::Backup(e.to_string()),
        OpenError::Io(e) => OpenError::Backup(e.to_string()),
        other => other,
    })
}

#[cfg(test)]
mod tests {
    use super::{BUSY_TIMEOUT_MS, open_database};
    use crate::migrations::Migration;
    use std::path::Path;

    fn single(version: u32, sql: &str) -> Vec<Migration> {
        vec![Migration {
            version,
            statements: vec![sql.to_owned()],
        }]
    }

    #[test]
    fn foreign_keys_enabled_and_read_back() {
        let conn = open_database(
            Path::new(":memory:"),
            "spec",
            &single(1, "CREATE TABLE t (x TEXT);"),
            "2026-01-01",
        )
        .unwrap();
        let enabled: i64 = conn
            .query_row("PRAGMA foreign_keys", [], |row| row.get(0))
            .unwrap();
        assert_eq!(enabled, 1);
    }

    #[test]
    fn busy_timeout_set_to_5000() {
        let conn = open_database(
            Path::new(":memory:"),
            "spec",
            &single(1, "CREATE TABLE t (x TEXT);"),
            "2026-01-01",
        )
        .unwrap();
        let busy: i64 = conn
            .query_row("PRAGMA busy_timeout", [], |row| row.get(0))
            .unwrap();
        assert_eq!(busy, i64::try_from(BUSY_TIMEOUT_MS).unwrap());
    }
}
