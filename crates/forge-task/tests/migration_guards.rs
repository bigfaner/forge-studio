//! 迁移守卫：指纹期望值、指纹不符与版本超限两种拒开路径及其零写入。

mod support;

use forge_task::errors::TaskError;
use forge_task::migrations::{TASK_DOMAIN, open_task_db, task_migrations};
use support::{DIGEST_V1, DIGEST_V2, DIGEST_V3, DIGEST_V4, reopen, statement_digests};

#[test]
fn four_fingerprints_match_spec_22() {
    let digests = statement_digests(&task_migrations());
    assert_eq!(digests, [DIGEST_V1, DIGEST_V2, DIGEST_V3, DIGEST_V4]);
}

#[test]
fn digest_mismatch_refuses_open_with_typed_code() {
    let root = tempfile::tempdir().expect("tempdir");
    let file = root.path().join("guard-digest.db");
    drop(open_task_db(&file, "2026-01-01").expect("build task domain"));

    let tamper = reopen(&file);
    tamper
        .execute(
            "UPDATE migration_digests SET digest = 'deadbeef' WHERE domain = ?1 AND version = 2",
            rusqlite::params![TASK_DOMAIN],
        )
        .expect("tamper digest row");
    drop(tamper);
    let before = domain_ledger_snapshot(&file);

    let err = open_task_db(&file, "2026-01-01").expect_err("digest mismatch must refuse open");
    assert!(
        matches!(err, TaskError::MigrationDigestMismatch { version: 2, .. }),
        "expected MigrationDigestMismatch(v2), got: {err:?}"
    );
    assert_eq!(err.code(), "ERR_DB_OPEN_DIGEST_MISMATCH");
    assert_eq!(domain_ledger_snapshot(&file), before, "拒开零写入");
}

#[test]
fn version_ahead_refuses_open_with_typed_code() {
    let root = tempfile::tempdir().expect("tempdir");
    let file = root.path().join("guard-ahead.db");
    drop(open_task_db(&file, "2026-01-01").expect("build task domain"));

    let ahead = reopen(&file);
    ahead
        .execute(
            "INSERT INTO schema_meta (domain, version, applied_at) VALUES (?1, 5, '2026-01-01')",
            rusqlite::params![TASK_DOMAIN],
        )
        .expect("seed version 5 row");
    drop(ahead);
    let before = domain_ledger_snapshot(&file);

    let err = open_task_db(&file, "2026-01-01").expect_err("version ahead must refuse open");
    assert!(
        matches!(err, TaskError::SchemaVersionAhead { found: 5, max: 4 }),
        "expected SchemaVersionAhead(found=5, max=4), got: {err:?}"
    );
    assert_eq!(err.code(), "ERR_DB_OPEN_VERSION_AHEAD");
    assert_eq!(domain_ledger_snapshot(&file), before, "拒开零写入");
}

fn domain_ledger_snapshot(file: &std::path::Path) -> (Vec<i64>, Vec<(i64, String)>) {
    let conn = reopen(file);
    (
        support::version_rows(&conn, TASK_DOMAIN),
        support::digest_rows(&conn, TASK_DOMAIN),
    )
}
