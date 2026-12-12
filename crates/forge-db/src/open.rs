//! 开库、PRAGMA 配置、打开期判定与迁移编排。

use std::path::Path;
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::Duration;

use rusqlite::{Connection, OpenFlags, params};

use crate::digest::digest_of;
use crate::errors::OpenError;
use crate::migrations::{
    Migration, apply_migration, ensure_mechanism_tables, read_current_version,
};

/// 忙等待上限（毫秒）：外部连接持写锁期间写语句排队而非即时 `SQLITE_BUSY`。
pub const BUSY_TIMEOUT_MS: u64 = 5_000;

/// 打开（或创建）库并校验/推进本域 schema 版本。
///
/// 固定次序：WAL + 忙等待 + 外键回读断言 → 机制表确保（含旧形状改造）→
/// 版本门（只判本域）→ 指纹校验与回填（只读本域行）→
/// 有待应用迁移且库文件已存在时先 `VACUUM INTO` 备份 → 逐版迁移。
///
/// 备份日期由调用方经时钟算好传入（UTC 的 `YYYY-MM-DD`）。
///
/// # Errors
///
/// 连接建立、PRAGMA 回读断言、机制表确保、版本门与指纹校验、迁移前备份
/// 或任一版迁移失败时返回 [`OpenError`]，句柄已关闭。
pub fn open_database(
    file: &Path,
    domain: &str,
    migrations: &[Migration],
    backup_date: &str,
) -> Result<Connection, OpenError> {
    let file_existed = file.exists();
    if let Some(parent) = file.parent()
        && !parent.as_os_str().is_empty()
    {
        std::fs::create_dir_all(parent)?;
    }
    let conn = Connection::open(file)?;
    match open_steps(&conn, domain, migrations, file, backup_date, file_existed) {
        Ok(()) => Ok(conn),
        Err(e) => {
            let _ = conn.close();
            Err(e)
        }
    }
}

/// 只读打开既有库：零迁移零 PRAGMA 写。
///
/// # Errors
///
/// 文件不存在或不可读时返回 [`OpenError`]。
pub fn open_readonly(file: &Path) -> Result<Connection, OpenError> {
    Ok(Connection::open_with_flags(
        file,
        OpenFlags::SQLITE_OPEN_READ_ONLY,
    )?)
}

fn open_steps(
    conn: &Connection,
    domain: &str,
    migrations: &[Migration],
    file: &Path,
    backup_date: &str,
    file_existed: bool,
) -> Result<(), OpenError> {
    configure_connection(conn)?;
    ensure_mechanism_tables(conn)?;
    let current = read_current_version(conn, domain)?;
    check_version_ceiling(current, migrations)?;
    check_digests(conn, domain, migrations, current)?;
    let pending: Vec<&Migration> = migrations.iter().filter(|m| m.version > current).collect();
    if !pending.is_empty() && file_existed {
        let target_version = pending.iter().map(|m| m.version).max().unwrap_or(current);
        backup_before_migrations(conn, file, target_version, backup_date)?;
    }
    for migration in &pending {
        apply_migration(conn, migration, domain)?;
    }
    Ok(())
}

fn configure_connection(conn: &Connection) -> Result<(), OpenError> {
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

/// 版本门只判本域：本域版本高于迁移序列上限即拒开。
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

/// 逐版本核对已应用版本的指纹：缺席按当前语句集回填，不一致拒开。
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

/// 迁移前自动备份：先 `VACUUM INTO` 产出含全部已提交数据的完整快照，
/// 再落到 `{file}.bak-{backup_date}-pre-v{target_version}`，落点已存在则不覆盖
/// （先落位者赢）。任一步失败删临时文件并拒迁移。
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
#[allow(clippy::unwrap_used, clippy::expect_used, clippy::pedantic)]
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
