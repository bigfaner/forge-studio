mod support;

use forge_db::open_database;
use forge_task::migrations::{TASK_DOMAIN, task_migrations};
use support::{
    APPEND_ONLY_TRIGGERS, DIGEST_V1, DIGEST_V2, DIGEST_V3, DIGEST_V4, SIX_TABLES, statement_digests,
};

#[test]
fn migration_fingerprints_match_dsh() {
    let digests = statement_digests(&task_migrations());
    assert_eq!(digests[0], DIGEST_V1);
    assert_eq!(digests[1], DIGEST_V2);
    assert_eq!(digests[2], DIGEST_V3);
    assert_eq!(digests[3], DIGEST_V4);
}

#[test]
fn empty_db_applies_task_loop_v1_to_v4() {
    let root = tempfile::tempdir().expect("tempdir");
    let file = root.path().join("fresh.db");
    let conn =
        open_database(&file, TASK_DOMAIN, &task_migrations(), "2026-01-01").expect("open fresh db");
    for table in SIX_TABLES {
        let count: i64 = conn
            .query_row(&format!("SELECT COUNT(*) FROM {table}"), [], |row| {
                row.get(0)
            })
            .unwrap_or_else(|e| panic!("表 {table} 不可读: {e}"));
        assert!(count >= 0, "表 {table} 计数异常");
    }
    let version_rows: i64 = conn
        .query_row(
            "SELECT COUNT(*) FROM schema_meta WHERE domain = ?1",
            rusqlite::params![TASK_DOMAIN],
            |row| row.get(0),
        )
        .expect("schema_meta count");
    assert_eq!(version_rows, 4);
}

#[test]
fn empty_db_lands_dsh_digests_per_version() {
    let root = tempfile::tempdir().expect("tempdir");
    let file = root.path().join("fresh.db");
    let conn =
        open_database(&file, TASK_DOMAIN, &task_migrations(), "2026-01-01").expect("open fresh db");
    let digests = statement_digests(&task_migrations());
    for (version, digest) in [1, 2, 3, 4].iter().zip(&digests) {
        let found: String = conn
            .query_row(
                "SELECT digest FROM migration_digests WHERE domain = ?1 AND version = ?2",
                rusqlite::params![TASK_DOMAIN, version],
                |row| row.get(0),
            )
            .expect("digest row");
        assert_eq!(&found, digest, "v{version} 指纹与 dsh 不一致");
    }
}

#[test]
fn six_append_only_triggers_exist_after_build() {
    let root = tempfile::tempdir().expect("tempdir");
    let file = root.path().join("fresh.db");
    let conn =
        open_database(&file, TASK_DOMAIN, &task_migrations(), "2026-01-01").expect("open fresh db");
    for trigger in APPEND_ONLY_TRIGGERS {
        let table: String = conn
            .query_row(
                "SELECT tbl_name FROM sqlite_master WHERE type = 'trigger' AND name = ?1",
                rusqlite::params![trigger],
                |row| row.get(0),
            )
            .unwrap_or_else(|e| panic!("触发器 {trigger} 不存在: {e}"));
        assert!(
            table == "task_settlements" || table == "task_checkpoints" || table == "task_records",
            "触发器 {trigger} 挂在意外表 {table} 上"
        );
    }
    let trigger_count: i64 = conn
        .query_row(
            "SELECT COUNT(*) FROM sqlite_master WHERE type = 'trigger' AND name LIKE 'trg_task_%'",
            [],
            |row| row.get(0),
        )
        .expect("trigger count");
    assert_eq!(trigger_count, 6);
}
