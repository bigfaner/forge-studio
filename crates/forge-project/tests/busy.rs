//! SQLite busy 原样上抛：临时文件库双连接，A `BEGIN IMMEDIATE` 持锁、B 写
//! → typed ERR_DB_BUSY 原样上抛（不静默重试），B 库状态不变；忙等待上限
//! 钉死为 forge_db 的固定 busy_timeout，断言即时、无 sleep 轮询。

mod support;

use forge_db::BUSY_TIMEOUT_MS;
use forge_project::service::{BugOutcome, ResolveBugInput};
use support::write_fixtures::{FX_PROJECT, fx_db_file, fx_record_input, fx_session, open_service};

#[cfg(test)]
fn count_of(file: &std::path::Path, sql: &str) -> i64 {
    support::reopen(file)
        .query_row(sql, [], |row| row.get(0))
        .expect("scalar count query")
}

#[cfg(test)]
fn bug_count(file: &std::path::Path) -> i64 {
    count_of(file, "SELECT COUNT(*) FROM project_bugs")
}

#[cfg(test)]
fn revision_count(file: &std::path::Path) -> i64 {
    count_of(file, "SELECT COUNT(*) FROM project_bug_revisions")
}

#[test]
fn busy_write_surfaces_typed_busy_and_keeps_db_unchanged() {
    let dir = tempfile::tempdir().expect("tempdir");
    let service = open_service(dir.path());
    let file = fx_db_file(dir.path());
    let bugs_before = bug_count(&file);
    let revisions_before = revision_count(&file);

    let holder = support::reopen(&file);
    holder
        .execute_batch("BEGIN IMMEDIATE")
        .expect("connection A holds the write lock");

    let error = service
        .record_bug(
            &fx_record_input("blocked record", None),
            &fx_session("fx", "fx"),
        )
        .expect_err("busy write must surface typed BUSY, no silent retry");
    assert_eq!(error.code(), "ERR_DB_BUSY");
    drop(holder);

    assert_eq!(bug_count(&file), bugs_before, "B 库状态不变");
    assert_eq!(revision_count(&file), revisions_before);
}

#[test]
fn busy_resolve_surfaces_typed_busy_and_keeps_status_open() {
    let dir = tempfile::tempdir().expect("tempdir");
    let service = open_service(dir.path());
    let file = fx_db_file(dir.path());
    let bug_id = service
        .record_bug(
            &fx_record_input("blocked resolve", None),
            &fx_session("fx", "fx"),
        )
        .expect("record")
        .card
        .row
        .id;
    let bugs_before = bug_count(&file);
    let revisions_before = revision_count(&file);

    let holder = support::reopen(&file);
    holder
        .execute_batch("BEGIN IMMEDIATE")
        .expect("connection A holds the write lock");

    let input = ResolveBugInput {
        project_key: FX_PROJECT.to_owned(),
        bug_id,
        outcome: BugOutcome::Fixed,
        commit_hash: Some("c".repeat(40)),
        fix_approach: Some("blocked fix".to_owned()),
        unresolved_reason: None,
        close_kind: None,
        close_reason: None,
        duplicate_of: None,
    };
    let error = service
        .resolve_bug(&input, &fx_session("fx", "fx"))
        .expect_err("busy resolve must surface typed BUSY");
    assert_eq!(error.code(), "ERR_DB_BUSY");
    drop(holder);

    let conn = support::reopen(&file);
    let (status, revisions): (String, i64) = conn
        .query_row(
            "SELECT bug_status, (SELECT COUNT(*) FROM project_bug_revisions) FROM project_bugs WHERE summary = ?1",
            ["blocked resolve"],
            |row| Ok((row.get(0)?, row.get(1)?)),
        )
        .expect("state query");
    assert_eq!(status, "open");
    assert_eq!(revisions, 0);
    assert_eq!(bug_count(&file), bugs_before);
    assert_eq!(revision_count(&file), revisions_before);
}

#[test]
fn busy_timeout_is_pinned_to_the_fixed_upper_bound() {
    assert_eq!(BUSY_TIMEOUT_MS, 5000, "固定忙等待上限，不做无界等待");

    let dir = tempfile::tempdir().expect("tempdir");
    let service = open_service(dir.path());
    let conn = service.shared_conn();
    let guard = conn.lock().expect("fixture conn lock");
    let busy_timeout: i64 = guard
        .query_row("PRAGMA busy_timeout", [], |row| row.get(0))
        .expect("busy_timeout pragma");
    let cap = i64::try_from(BUSY_TIMEOUT_MS).expect("busy timeout fits i64");
    assert_eq!(busy_timeout, cap);
}
