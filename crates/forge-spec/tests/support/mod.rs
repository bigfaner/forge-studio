#![allow(dead_code, reason = "共用支撑模块，各测试目标按需取用")]

use std::path::{Path, PathBuf};

use forge_db::Migration;
use forge_db::digest_of;
use forge_db::open_database;
use forge_spec::machines::SpecStatus;

// 测试种子专用：绕过流转事务直接置位 spec_status。
pub(crate) fn seed_spec_status(
    conn: &rusqlite::Connection,
    id: &str,
    status: SpecStatus,
    updated_at: &str,
) -> rusqlite::Result<()> {
    conn.execute(
        "UPDATE spec_specs SET spec_status = ?1, updated_at = ?2 WHERE id = ?3",
        rusqlite::params![
            forge_spec::repos::spec_status_to_str(status),
            updated_at,
            id
        ],
    )?;
    Ok(())
}

pub(crate) const DIGEST_V1: &str =
    "ef036e910dbb5c21a345aee7507a50efab7e2ebf64bf641c97b072a6415080bd";
pub(crate) const DIGEST_V2: &str =
    "5eb65e675b0946aaad710fd2d8d03e2d37aa23e24085e4bbd2d3c61b2d056eae";
pub(crate) const DIGEST_V3: &str =
    "a1726f335714525c691f4f2951e74c98d018db09623c35f4004471458dc7f272";

pub(crate) const SPEC_TABLES: [&str; 8] = [
    "spec_specs",
    "spec_goals",
    "spec_acs",
    "spec_docs",
    "spec_transitions",
    "spec_roadmaps",
    "spec_milestones",
    "spec_reviews",
];

// 逐版以 1..=k 前缀开库，模拟 dsh 渐进升级的迁移史与指纹落库。
#[cfg(test)]
pub(crate) fn build_shared_db_sample() -> (tempfile::TempDir, PathBuf) {
    let root = tempfile::tempdir().expect("tempdir");
    let file = root.path().join("shared.db");
    let migrations = forge_spec::migrations::spec_migrations();
    for k in 1..=migrations.len() {
        let prefix: Vec<Migration> = migrations[..k].to_vec();
        let _conn = open_database(
            &file,
            forge_spec::migrations::SPEC_DOMAIN,
            &prefix,
            "2026-01-01",
        )
        .expect("per-version open");
    }
    (root, file)
}

#[cfg(test)]
pub(crate) fn statement_digests(migrations: &[Migration]) -> Vec<String> {
    migrations
        .iter()
        .map(|m| digest_of(&m.statements))
        .collect()
}

#[cfg(test)]
pub(crate) fn assert_spec_tables_readable(conn: &rusqlite::Connection) {
    for table in SPEC_TABLES {
        let count: i64 = conn
            .query_row(&format!("SELECT COUNT(*) FROM {table}"), [], |row| {
                row.get(0)
            })
            .unwrap_or_else(|e| panic!("表 {table} 不可读: {e}"));
        assert!(count >= 0, "表 {table} 计数异常");
    }
}

#[cfg(test)]
pub(crate) fn remove_backup_files(file: &Path) {
    let stem = file.to_string_lossy().into_owned();
    for entry in std::fs::read_dir(file.parent().expect("parent")).expect("read_dir") {
        let path = entry.expect("entry").path();
        if path.to_string_lossy().starts_with(&format!("{stem}.bak-")) {
            let _ = std::fs::remove_file(path);
        }
    }
}
