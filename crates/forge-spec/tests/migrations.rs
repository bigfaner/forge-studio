mod support;

use forge_db::digest_of;
use forge_db::open_database;
use forge_spec::migrations::{SPEC_DOMAIN, spec_migrations};
use support::{
    DIGEST_V1, DIGEST_V2, DIGEST_V3, assert_spec_tables_readable, build_shared_db_sample,
    remove_backup_files, statement_digests,
};

#[test]
fn migration_fingerprints_match_dsh() {
    let digests = statement_digests(&spec_migrations());
    assert_eq!(digests[0], DIGEST_V1);
    assert_eq!(digests[1], DIGEST_V2);
    assert_eq!(digests[2], DIGEST_V3);
}

#[test]
fn empty_db_applies_migrations_and_lands_dsh_digests() {
    let root = tempfile::tempdir().expect("tempdir");
    let file = root.path().join("fresh.db");
    let conn =
        open_database(&file, SPEC_DOMAIN, &spec_migrations(), "2026-01-01").expect("open fresh db");
    let digests = statement_digests(&spec_migrations());
    for (version, digest) in [1, 2, 3].iter().zip(&digests) {
        let found: String = conn
            .query_row(
                "SELECT digest FROM migration_digests WHERE domain = ?1 AND version = ?2",
                rusqlite::params![SPEC_DOMAIN, version],
                |row| row.get(0),
            )
            .expect("digest row");
        assert_eq!(&found, digest, "v{version} 指纹与 dsh 不一致");
    }
    let version_rows: i64 = conn
        .query_row(
            "SELECT COUNT(*) FROM schema_meta WHERE domain = ?1",
            rusqlite::params![SPEC_DOMAIN],
            |row| row.get(0),
        )
        .expect("schema_meta count");
    assert_eq!(version_rows, 3);
}

#[test]
fn shared_db_sample_opens_with_eight_spec_tables() {
    let (root, file) = build_shared_db_sample();
    let conn = open_database(&file, SPEC_DOMAIN, &spec_migrations(), "2026-01-01")
        .expect("open shared sample");
    assert_spec_tables_readable(&conn);
    let current: i64 = conn
        .query_row(
            "SELECT MAX(version) FROM schema_meta WHERE domain = ?1",
            rusqlite::params![SPEC_DOMAIN],
            |row| row.get(0),
        )
        .expect("max version");
    assert_eq!(current, 3);
    // 逐版迁移史建库时既有文件触发过迁移前备份，样本收尾清掉。
    drop(conn);
    remove_backup_files(&file);
    drop(root);
}

#[test]
fn digest_of_is_sha256_of_json_statements() {
    assert_eq!(
        digest_of(&["a".to_owned()]),
        "0eb5b8d6f81bc677da8a08567cc4fa9a06a57e9ec8da85ed73a7f62727996002"
    );
}
