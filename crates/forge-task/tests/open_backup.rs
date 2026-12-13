//! 迁移备份语义切片：有待应用迁移时开库先备份，备份保留迁移前数据。
//!
//! v3 时点没有可用的建卡公开写径（add 写径引用 v4 才有的 tiers 列），
//! 迁移前数据改经检查点公开写径产生（task_checkpoints 自 v1 即存在、零 FK）。

mod support;

use forge_task::checkpoints::CheckpointMark;
use forge_task::migrations::open_task_db;
use support::{append_fixture_checkpoint, backup_file_names, fixed_clock, open_task_db_upto};

#[cfg(test)]
fn column_names(conn: &rusqlite::Connection, table: &str) -> Vec<String> {
    let mut statement = conn
        .prepare(&format!("PRAGMA table_info({table})"))
        .expect("pragma table_info");
    let rows = statement
        .query_map([], |row| row.get::<_, String>(1))
        .expect("query columns");
    rows.collect::<Result<Vec<_>, _>>().expect("column rows")
}

#[test]
fn pending_migration_backs_up_db_file_before_applying() {
    let root = tempfile::tempdir().expect("tempdir");
    let file = root.path().join("t.db");
    drop(open_task_db_upto(&file, 3));
    {
        let conn = rusqlite::Connection::open(&file).expect("reopen v3 db");
        let clock = fixed_clock();
        append_fixture_checkpoint(
            &conn,
            &clock,
            "test-project",
            "backup-spec",
            CheckpointMark::Stabilized,
        );
    }

    let conn = open_task_db(&file, "2026-02-02").expect("open with pending v4");

    let backup = root.path().join(format!(
        "{}.bak-2026-02-02-pre-v4",
        file.file_name().unwrap().to_string_lossy()
    ));
    assert!(
        backup.exists(),
        "备份文件应落在库文件同目录: {}",
        backup.display()
    );

    let bak =
        rusqlite::Connection::open_with_flags(&backup, rusqlite::OpenFlags::SQLITE_OPEN_READ_ONLY)
            .expect("open backup");
    let bak_columns = column_names(&bak, "task_tasks");
    assert!(
        bak_columns.contains(&"facets".to_owned()),
        "备份应是迁移前 v3 结构"
    );
    assert!(!bak_columns.contains(&"tiers".to_owned()));
    let seeded_in_backup: i64 = bak
        .query_row(
            "SELECT COUNT(*) FROM task_checkpoints WHERE slug = 'backup-spec'",
            [],
            |row| row.get(0),
        )
        .expect("count seeded rows in backup");
    assert_eq!(seeded_in_backup, 1, "备份应保留迁移前数据");

    let live_columns = column_names(&conn, "task_tasks");
    assert!(
        live_columns.contains(&"tiers".to_owned()),
        "主库应已应用 v4"
    );
    assert!(!live_columns.contains(&"facets".to_owned()));
    let seeded_in_live: i64 = conn
        .query_row(
            "SELECT COUNT(*) FROM task_checkpoints WHERE slug = 'backup-spec'",
            [],
            |row| row.get(0),
        )
        .expect("count seeded rows in live db");
    assert_eq!(seeded_in_live, 1, "迁移不得丢数据");

    let leftovers = backup_file_names(root.path());
    assert!(
        leftovers
            .iter()
            .all(|name| name.ends_with(".bak-2026-02-02-pre-v4")),
        "不应有 .tmp 残留或多余备份: {leftovers:?}"
    );
}

#[test]
fn fully_migrated_reopen_creates_no_backup() {
    let root = tempfile::tempdir().expect("tempdir");
    let file = root.path().join("t.db");
    drop(open_task_db(&file, "2026-01-01").expect("build full db"));

    let conn = open_task_db(&file, "2026-02-02").expect("reopen fully migrated db");
    drop(conn);

    let backups = backup_file_names(root.path());
    assert!(backups.is_empty(), "无待应用迁移时不应备份: {backups:?}");
}

#[test]
fn nonexistent_file_migrates_without_backup() {
    let root = tempfile::tempdir().expect("tempdir");
    let file = root.path().join("fresh.db");

    let conn = open_task_db(&file, "2026-02-02").expect("open fresh db");
    drop(conn);

    let backups = backup_file_names(root.path());
    assert!(backups.is_empty(), "库文件不存在时不应备份: {backups:?}");
}
