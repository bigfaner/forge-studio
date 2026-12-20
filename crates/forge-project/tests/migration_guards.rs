//! 迁移守卫：指纹期望值、指纹不符与版本超限两种拒开路径及其零写入。

mod support;

use forge_project::errors::ProjectError;
use forge_project::migrations::PROJECT_DOMAIN;
use support::{DIGEST_V1, DIGEST_V2, domain_ledger_snapshot, migrations_digests, reopen};

#[test]
fn two_fingerprints_match_pinned_dsh_commit() {
    assert_eq!(
        migrations_digests(),
        [DIGEST_V1.to_owned(), DIGEST_V2.to_owned()],
        "project 域 v1–v2 指纹须逐项等于钉住提交 91a4736d 的语句摘要"
    );
}

#[test]
fn digest_mismatch_refuses_open_with_typed_code() {
    let root = tempfile::tempdir().expect("tempdir");
    let file = root.path().join("guard-digest.db");
    drop(support::open_project_fixture_db(&file));

    let tamper = reopen(&file);
    tamper
        .execute(
            "UPDATE migration_digests SET digest = 'deadbeef' WHERE domain = ?1 AND version = 2",
            rusqlite::params![PROJECT_DOMAIN],
        )
        .expect("tamper digest row");
    drop(tamper);
    let before = domain_ledger_snapshot(&file);

    let err =
        support::open_project_fixture_db(&file).expect_err("digest mismatch must refuse open");
    assert!(
        matches!(
            err,
            ProjectError::MigrationDigestMismatch { version: 2, .. }
        ),
        "expected MigrationDigestMismatch(v2), got: {err:?}"
    );
    assert_eq!(err.code(), "ERR_DB_OPEN_DIGEST_MISMATCH");
    assert_eq!(domain_ledger_snapshot(&file), before, "拒开零写入");
}

#[test]
fn version_ahead_refuses_open_with_typed_code() {
    let root = tempfile::tempdir().expect("tempdir");
    let file = root.path().join("guard-ahead.db");
    drop(support::open_project_fixture_db(&file));

    let ahead = reopen(&file);
    ahead
        .execute(
            "INSERT INTO schema_meta (domain, version, applied_at) VALUES (?1, 5, '2026-01-01')",
            rusqlite::params![PROJECT_DOMAIN],
        )
        .expect("seed version 5 row");
    drop(ahead);
    let before = domain_ledger_snapshot(&file);

    let err = support::open_project_fixture_db(&file).expect_err("version ahead must refuse open");
    assert!(
        matches!(err, ProjectError::SchemaVersionAhead { found: 5, max: 2 }),
        "expected SchemaVersionAhead(found=5, max=2), got: {err:?}"
    );
    assert_eq!(err.code(), "ERR_DB_OPEN_VERSION_AHEAD");
    assert_eq!(domain_ledger_snapshot(&file), before, "拒开零写入");
}
