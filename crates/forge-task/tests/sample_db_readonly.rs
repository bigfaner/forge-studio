//! 共库样本只读打开核对（样本含会话内容不入 git：测试内按 dsh 迁移链现建，其它域只落版本与指纹行）。
//! 真机共库的只读锚点见 real_db_readonly.rs。

mod support;

use std::path::Path;

use forge_db::{open_database, open_readonly};
use forge_task::migrations::task_migrations;
use support::{
    APPEND_ONLY_TRIGGERS, DomainLedgerRows, OTHER_DOMAINS, SIX_TABLES, TASK_DOMAIN,
    build_shared_sample_db, digest_rows, schema_snapshot, version_rows,
};

fn build_sample(root: &Path) -> std::path::PathBuf {
    let file = root.join("shared-sample.db");
    build_shared_sample_db(&file);
    file
}

#[test]
fn sample_db_opens_and_reads_six_task_tables() {
    let root = tempfile::tempdir().expect("tempdir");
    let file = build_sample(root.path());
    let conn = open_database(&file, TASK_DOMAIN, &task_migrations(), "2026-01-01")
        .expect("open shared sample");
    for table in SIX_TABLES {
        let count: i64 = conn
            .query_row(&format!("SELECT COUNT(*) FROM {table}"), [], |row| {
                row.get(0)
            })
            .unwrap_or_else(|e| panic!("表 {table} 不可读: {e}"));
        assert!(count >= 0, "表 {table} 计数异常");
    }
    for trigger in APPEND_ONLY_TRIGGERS {
        let found: String = conn
            .query_row(
                "SELECT name FROM sqlite_master WHERE type = 'trigger' AND name = ?1",
                rusqlite::params![trigger],
                |row| row.get(0),
            )
            .unwrap_or_else(|e| panic!("触发器 {trigger} 不可读: {e}"));
        assert_eq!(found, trigger);
    }
}

#[test]
fn open_leaves_schema_snapshot_unchanged() {
    let root = tempfile::tempdir().expect("tempdir");
    let file = build_sample(root.path());
    let before = {
        let conn = open_readonly(&file).expect("readonly open before snapshot");
        schema_snapshot(&conn)
    };
    let conn = open_database(&file, TASK_DOMAIN, &task_migrations(), "2026-01-01")
        .expect("open shared sample");
    let after = schema_snapshot(&conn);
    assert_eq!(
        before, after,
        "开库前后库结构快照出现差异（样本库已到 v4，开库不得触碰结构）"
    );
}

#[test]
fn open_leaves_other_domain_version_rows_unchanged() {
    let root = tempfile::tempdir().expect("tempdir");
    let file = build_sample(root.path());
    let before: DomainLedgerRows = {
        let conn = open_readonly(&file).expect("readonly open before rows");
        OTHER_DOMAINS
            .iter()
            .map(|domain| {
                (
                    (*domain),
                    version_rows(&conn, domain),
                    digest_rows(&conn, domain),
                )
            })
            .collect()
    };
    let conn = open_database(&file, TASK_DOMAIN, &task_migrations(), "2026-01-01")
        .expect("open shared sample");
    for (domain, versions_before, digests_before) in before {
        assert_eq!(
            version_rows(&conn, domain),
            versions_before,
            "域 {domain} 的版本行被开库改动"
        );
        assert_eq!(
            digest_rows(&conn, domain),
            digests_before,
            "域 {domain} 的指纹行被开库改动"
        );
    }
}
