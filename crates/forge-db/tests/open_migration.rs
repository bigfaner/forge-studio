//! 开库与迁移的集成测试：全部用真实 SQLite，临时文件库承载并发、备份与四类打开期判定。

use std::path::Path;
use std::time::Duration;

use forge_db::{BUSY_TIMEOUT_MS, Migration, OpenError, digest_of, open_database, open_readonly};
use rusqlite::Connection;
use tempfile::TempDir;

const DATE: &str = "2026-12-12";
const DOMAIN: &str = "spec";

fn migration(version: u32, statements: &[&str]) -> Migration {
    Migration {
        version,
        statements: statements.iter().map(|s| (*s).to_owned()).collect(),
    }
}

/// v3 为整表重建形态：重建期间允许外键暂态悬空。
fn test_migrations() -> Vec<Migration> {
    vec![
        migration(
            1,
            &["CREATE TABLE spec_projects (id INTEGER PRIMARY KEY, name TEXT NOT NULL);"],
        ),
        migration(
            2,
            &[
                "CREATE TABLE spec_goals (id INTEGER PRIMARY KEY, project_id INTEGER NOT NULL REFERENCES spec_projects(id), title TEXT NOT NULL);",
            ],
        ),
        migration(
            3,
            &[
                "CREATE TABLE spec_projects_new (id INTEGER PRIMARY KEY, name TEXT NOT NULL);",
                "INSERT INTO spec_projects_new (id, name) SELECT id, name FROM spec_projects;",
                "DROP TABLE spec_projects;",
                "ALTER TABLE spec_projects_new RENAME TO spec_projects;",
            ],
        ),
    ]
}

fn temp_db(dir: &TempDir) -> std::path::PathBuf {
    dir.path().join("forge.db")
}

#[cfg(test)]
fn scalar(conn: &Connection, sql: &str) -> i64 {
    conn.query_row(sql, [], |row| row.get(0)).unwrap()
}

#[cfg(test)]
fn open_migrated(dir: &TempDir) -> Connection {
    open_database(&temp_db(dir), DOMAIN, &test_migrations(), DATE).unwrap()
}

#[test]
fn empty_db_migrates_and_records_fingerprints() {
    let dir = TempDir::new().unwrap();
    let conn = open_migrated(&dir);
    let versions: Vec<i64> = {
        let mut stmt = conn
            .prepare("SELECT version FROM schema_meta WHERE domain = ?1 ORDER BY version")
            .unwrap();
        stmt.query_map([DOMAIN], |row| row.get(0))
            .unwrap()
            .map(|r| r.unwrap())
            .collect()
    };
    assert_eq!(versions, vec![1, 2, 3]);
    for expected in test_migrations() {
        let found: String = conn
            .query_row(
                "SELECT digest FROM migration_digests WHERE domain = ?1 AND version = ?2",
                [DOMAIN, &expected.version.to_string()],
                |row| row.get(0),
            )
            .unwrap();
        assert_eq!(found, digest_of(&expected.statements));
    }
    let tables: i64 = scalar(
        &conn,
        "SELECT COUNT(*) FROM sqlite_master WHERE name IN ('spec_projects', 'spec_goals')",
    );
    assert_eq!(tables, 2);
    let mode: String = conn
        .query_row("PRAGMA journal_mode", [], |row| row.get(0))
        .unwrap();
    assert_eq!(mode, "wal");
}

#[test]
fn reopened_migrated_db_leaves_structure_snapshot_unchanged() {
    let dir = TempDir::new().unwrap();
    drop(open_migrated(&dir));
    let db = temp_db(&dir);
    let before = structure_snapshot(&db);
    open_database(&db, DOMAIN, &test_migrations(), DATE).unwrap();
    let after = structure_snapshot(&db);
    assert_eq!(before, after);
}

#[cfg(test)]
fn structure_snapshot(path: &Path) -> Vec<(String, String)> {
    let conn = Connection::open(path).unwrap();
    let mut stmt = conn
        .prepare("SELECT name, ifnull(sql, '') FROM sqlite_master ORDER BY name")
        .unwrap();
    stmt.query_map([], |row| Ok((row.get(0).unwrap(), row.get(1).unwrap())))
        .unwrap()
        .map(|r| r.unwrap())
        .collect()
}

#[test]
fn other_domain_version_rows_survive_spec_migration() {
    let dir = TempDir::new().unwrap();
    let db = temp_db(&dir);
    {
        let conn = open_database(&db, "task", &[], DATE).unwrap();
        conn.execute_batch(
            "INSERT INTO schema_meta (domain, version, applied_at) VALUES ('task', 5, 't');
             INSERT INTO migration_digests (domain, version, digest) VALUES ('task', 5, 'd5');",
        )
        .unwrap();
    }
    open_database(&db, DOMAIN, &test_migrations(), DATE).unwrap();
    let conn = Connection::open(&db).unwrap();
    let task_version: i64 = conn
        .query_row(
            "SELECT version FROM schema_meta WHERE domain = 'task'",
            [],
            |row| row.get(0),
        )
        .unwrap();
    assert_eq!(task_version, 5);
    let task_digest: String = conn
        .query_row(
            "SELECT digest FROM migration_digests WHERE domain = 'task'",
            [],
            |row| row.get(0),
        )
        .unwrap();
    assert_eq!(task_digest, "d5");
    let spec_rows: i64 = scalar(
        &conn,
        "SELECT COUNT(*) FROM schema_meta WHERE domain = 'spec'",
    );
    assert_eq!(spec_rows, 3);
}

#[test]
fn foreign_keys_enabled_and_enforced_on_open() {
    let dir = TempDir::new().unwrap();
    let conn = open_migrated(&dir);
    let enabled: i64 = conn
        .query_row("PRAGMA foreign_keys", [], |row| row.get(0))
        .unwrap();
    assert_eq!(enabled, 1);
    let violated = conn
        .execute(
            "INSERT INTO spec_goals (id, project_id, title) VALUES (1, 99, 'dangling')",
            [],
        )
        .unwrap_err();
    assert!(violated.to_string().contains("FOREIGN KEY"));
}

#[test]
fn busy_timeout_set_to_5000_ms() {
    let dir = TempDir::new().unwrap();
    let conn = open_migrated(&dir);
    let busy: i64 = conn
        .query_row("PRAGMA busy_timeout", [], |row| row.get(0))
        .unwrap();
    assert_eq!(busy, i64::try_from(BUSY_TIMEOUT_MS).unwrap());
}

#[test]
fn concurrent_opens_apply_each_migration_once() {
    let dir = TempDir::new().unwrap();
    let db = temp_db(&dir);
    // 先以空迁移序列开一次库：文件与 WAL 形态就位，进程内并发首开不再有
    // journal_mode 切换的即时忙窗口，迁移竞争只发生在机制表与迁移语句上。
    open_database(&db, "warmup", &[], DATE).unwrap();
    let handles: Vec<_> = (0..4)
        .map(|_| {
            let path = db.clone();
            std::thread::spawn(move || open_database(&path, DOMAIN, &test_migrations(), DATE))
        })
        .collect();
    for handle in handles {
        handle.join().unwrap().unwrap();
    }
    let conn = Connection::open(&db).unwrap();
    let versions: Vec<i64> = {
        let mut stmt = conn
            .prepare("SELECT version FROM schema_meta WHERE domain = ?1 ORDER BY version")
            .unwrap();
        stmt.query_map([DOMAIN], |row| row.get(0))
            .unwrap()
            .map(|r| r.unwrap())
            .collect()
    };
    assert_eq!(versions, vec![1, 2, 3]);
    let digests: i64 = scalar(
        &conn,
        "SELECT COUNT(*) FROM migration_digests WHERE domain = 'spec'",
    );
    assert_eq!(digests, 3);
}

#[test]
fn migration_waits_for_held_write_lock_then_applies() {
    let dir = TempDir::new().unwrap();
    let db = temp_db(&dir);
    drop(open_database(&db, DOMAIN, &test_migrations()[..1], DATE).unwrap());
    let holder = Connection::open(&db).unwrap();
    holder.execute_batch("BEGIN IMMEDIATE").unwrap();
    let path = db.clone();
    let handle = std::thread::spawn(move || open_database(&path, DOMAIN, &test_migrations(), DATE));
    std::thread::sleep(Duration::from_millis(200));
    holder.execute_batch("COMMIT").unwrap();
    let conn = handle.join().unwrap().unwrap();
    let version: i64 = conn
        .query_row(
            "SELECT MAX(version) FROM schema_meta WHERE domain = 'spec'",
            [],
            |row| row.get(0),
        )
        .unwrap();
    assert_eq!(version, 3);
}

#[test]
fn concurrent_second_writer_succeeds_or_reports_busy() {
    let dir = TempDir::new().unwrap();
    let conn = open_migrated(&dir);
    let other = Connection::open(temp_db(&dir)).unwrap();
    other.execute_batch("BEGIN IMMEDIATE").unwrap();
    other
        .execute(
            "INSERT INTO spec_projects (id, name) VALUES (1, 'other')",
            [],
        )
        .unwrap();
    let result = conn.execute(
        "INSERT INTO spec_projects (id, name) VALUES (2, 'self')",
        [],
    );
    match result {
        Ok(_) => {}
        Err(e) => {
            let busy = matches!(
                e,
                rusqlite::Error::SqliteFailure(f, _) if f.code == rusqlite::ErrorCode::DatabaseBusy
            );
            assert!(busy, "应是忙错误: {e}");
        }
    }
    other.execute_batch("COMMIT").unwrap();
}

#[test]
fn committed_write_visible_to_other_connection_without_reopen() {
    let dir = TempDir::new().unwrap();
    let conn = open_migrated(&dir);
    let other = Connection::open(temp_db(&dir)).unwrap();
    conn.execute(
        "INSERT INTO spec_projects (id, name) VALUES (1, 'visible')",
        [],
    )
    .unwrap();
    let names: Vec<String> = {
        let mut stmt = other.prepare("SELECT name FROM spec_projects").unwrap();
        stmt.query_map([], |row| row.get(0))
            .unwrap()
            .map(|r| r.unwrap())
            .collect()
    };
    assert_eq!(names, vec!["visible".to_owned()]);
}

#[test]
fn existing_file_backed_up_before_pending_migration() {
    let dir = TempDir::new().unwrap();
    let db = temp_db(&dir);
    drop(open_database(&db, DOMAIN, &test_migrations()[..1], DATE).unwrap());
    open_database(&db, DOMAIN, &test_migrations(), DATE).unwrap();
    let backup = dir.path().join(format!("forge.db.bak-{DATE}-pre-v3"));
    assert!(backup.exists(), "备份文件应存在");
    let bak = Connection::open(&backup).unwrap();
    let tables: i64 = scalar(
        &bak,
        "SELECT COUNT(*) FROM sqlite_master WHERE name = 'spec_goals'",
    );
    assert_eq!(tables, 0, "备份应是迁移前的 v1 状态");
    let projects: i64 = scalar(
        &bak,
        "SELECT COUNT(*) FROM sqlite_master WHERE name = 'spec_projects'",
    );
    assert_eq!(projects, 1);
    let leftovers: Vec<String> = std::fs::read_dir(dir.path())
        .unwrap()
        .flatten()
        .filter(|e| {
            e.path()
                .extension()
                .is_some_and(|ext| ext.eq_ignore_ascii_case("tmp"))
        })
        .filter_map(|e| e.file_name().into_string().ok())
        .collect();
    assert!(leftovers.is_empty(), "临时备份文件应被清理: {leftovers:?}");
}

#[test]
fn nonexistent_file_migrates_without_backup() {
    let dir = TempDir::new().unwrap();
    let db = temp_db(&dir);
    open_database(&db, DOMAIN, &test_migrations(), DATE).unwrap();
    let backups: Vec<String> = std::fs::read_dir(dir.path())
        .unwrap()
        .flatten()
        .filter_map(|e| e.file_name().into_string().ok())
        .filter(|n| n.contains(".bak-"))
        .collect();
    assert!(backups.is_empty(), "库文件不存在时不应备份: {backups:?}");
}

#[test]
fn digest_mismatch_refuses_open_with_version_hint() {
    let dir = TempDir::new().unwrap();
    let db = temp_db(&dir);
    drop(open_migrated(&dir));
    {
        let conn = Connection::open(&db).unwrap();
        conn.execute_batch("UPDATE migration_digests SET digest = 'tampered' WHERE domain = 'spec' AND version = 2")
            .unwrap();
    }
    let err = open_database(&db, DOMAIN, &test_migrations(), DATE).unwrap_err();
    assert!(
        matches!(err, OpenError::DigestMismatch { version: 2, .. }),
        "应是指纹不一致拒开: {err:?}"
    );
}

#[test]
fn missing_digest_backfilled_from_current_statements() {
    let dir = TempDir::new().unwrap();
    let db = temp_db(&dir);
    drop(open_migrated(&dir));
    {
        let conn = Connection::open(&db).unwrap();
        conn.execute_batch("DELETE FROM migration_digests WHERE domain = 'spec' AND version = 2")
            .unwrap();
    }
    let conn = open_database(&db, DOMAIN, &test_migrations(), DATE).unwrap();
    let digest: String = conn
        .query_row(
            "SELECT digest FROM migration_digests WHERE domain = 'spec' AND version = 2",
            [],
            |row| row.get(0),
        )
        .unwrap();
    assert_eq!(digest, digest_of(&test_migrations()[1].statements));
}

#[test]
fn version_ahead_refuses_open() {
    let dir = TempDir::new().unwrap();
    let db = temp_db(&dir);
    drop(open_migrated(&dir));
    {
        let conn = Connection::open(&db).unwrap();
        conn.execute_batch(
            "INSERT INTO schema_meta (domain, version, applied_at) VALUES ('spec', 9, 't')",
        )
        .unwrap();
    }
    let err = open_database(&db, DOMAIN, &test_migrations(), DATE).unwrap_err();
    assert!(
        matches!(err, OpenError::VersionAhead { found: 9, max: 3 }),
        "应是版本超前拒开: {err:?}"
    );
}

#[test]
fn empty_domain_legacy_rows_open_with_warning() {
    let dir = TempDir::new().unwrap();
    let db = temp_db(&dir);
    drop(open_migrated(&dir));
    {
        let conn = Connection::open(&db).unwrap();
        conn.execute_batch(
            "INSERT INTO schema_meta (domain, version, applied_at) VALUES ('', 2, 'legacy');
             INSERT INTO migration_digests (domain, version, digest) VALUES ('', 2, 'legacy-digest');",
        )
        .unwrap();
    }
    let conn = open_database(&db, DOMAIN, &test_migrations(), DATE).unwrap();
    let version: i64 = conn
        .query_row(
            "SELECT MAX(version) FROM schema_meta WHERE domain = 'spec'",
            [],
            |row| row.get(0),
        )
        .unwrap();
    assert_eq!(version, 3);
    let legacy: i64 = scalar(&conn, "SELECT COUNT(*) FROM schema_meta WHERE domain = ''");
    assert_eq!(legacy, 1, "空域旧行原样保留");
}

#[test]
fn readonly_open_cannot_write() {
    let dir = TempDir::new().unwrap();
    drop(open_migrated(&dir));
    let conn = open_readonly(&temp_db(&dir)).unwrap();
    let count: i64 = scalar(&conn, "SELECT COUNT(*) FROM schema_meta");
    assert!(count > 0);
    let err = conn
        .execute("INSERT INTO spec_projects (id, name) VALUES (1, 'x')", [])
        .expect_err("只读连接必须拒绝写入");
    assert_eq!(
        err.sqlite_error_code(),
        Some(rusqlite::ErrorCode::ReadOnly),
        "应报 SQLITE_READONLY，实际：{err}"
    );
}
