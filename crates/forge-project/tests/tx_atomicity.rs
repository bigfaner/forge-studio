//! 同事务性：登记只写 bugs 行（复发链校验同事务、不写 bug_revisions）；
//! 修订 / 终态成功时 bug 行与 revisions 行同时在场；中途失败两者皆无
//! （失败注入走 3.1 预留的 tx_write_probe 合规缝，不进正式路径）。

mod support;

use forge_project::errors::ProjectError;
use forge_project::repos::BugStatus;
use forge_project::service::{BugOutcome, ResolveBugInput, UpdateBugInput};
use support::write_fixtures::{FX_PROJECT, fx_db_file, fx_record_input, fx_session, open_service};

fn fx_fixed(bug_id: &str) -> ResolveBugInput {
    ResolveBugInput {
        project_key: FX_PROJECT.to_owned(),
        bug_id: bug_id.to_owned(),
        outcome: BugOutcome::Fixed,
        commit_hash: Some("b".repeat(40)),
        fix_approach: Some("atomic fix".to_owned()),
        unresolved_reason: None,
        close_kind: None,
        close_reason: None,
        duplicate_of: None,
    }
}

fn fx_update(bug_id: &str) -> UpdateBugInput {
    UpdateBugInput {
        project_key: FX_PROJECT.to_owned(),
        bug_id: bug_id.to_owned(),
        note: "atomic revision note".to_owned(),
        summary: Some("revised atomically".to_owned()),
        ..UpdateBugInput::default()
    }
}

fn fx_closed_not_a_bug(bug_id: &str) -> ResolveBugInput {
    ResolveBugInput {
        project_key: FX_PROJECT.to_owned(),
        bug_id: bug_id.to_owned(),
        outcome: BugOutcome::Closed,
        commit_hash: None,
        fix_approach: None,
        unresolved_reason: None,
        close_kind: Some(forge_project::repos::CloseKind::NotABug),
        close_reason: Some("not a defect".to_owned()),
        duplicate_of: None,
    }
}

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
fn record_writes_only_bugs_row_and_never_bug_revisions() {
    let dir = tempfile::tempdir().expect("tempdir");
    let service = open_service(dir.path());
    let file = fx_db_file(dir.path());

    let plain = service
        .record_bug(
            &fx_record_input("plain record", Some("atomic")),
            &fx_session("fx", "fx"),
        )
        .expect("plain record")
        .card
        .row;
    assert_eq!(plain.bug_status, BugStatus::Open);
    assert_eq!(bug_count(&file), 1);
    assert_eq!(revision_count(&file), 0);

    let mut recurrence_input = fx_record_input("recurrence record", Some("atomic"));
    recurrence_input.recurrence_of = Some(plain.id.clone());
    service
        .record_bug(&recurrence_input, &fx_session("fx", "fx"))
        .expect("recurrence record");
    assert_eq!(bug_count(&file), 2);
    assert_eq!(revision_count(&file), 0);
}

#[test]
fn record_recurrence_validation_and_insert_share_one_transaction() {
    let dir = tempfile::tempdir().expect("tempdir");
    let service = open_service(dir.path());
    let file = fx_db_file(dir.path());
    let target = service
        .record_bug(
            &fx_record_input("chain root", Some("atomic")),
            &fx_session("fx", "fx"),
        )
        .expect("record root")
        .card
        .row
        .id;
    service
        .resolve_bug(&fx_closed_not_a_bug(&target), &fx_session("fx", "fx"))
        .expect("close root");
    assert_eq!(bug_count(&file), 1);
    let revisions_before = revision_count(&file);

    let mut recurrence = fx_record_input("recurrence of closed", Some("atomic"));
    recurrence.recurrence_of = Some(target);
    let error = service
        .record_bug(&recurrence, &fx_session("fx", "fx"))
        .expect_err("closed recurrence target must be rejected in the same transaction");
    assert_eq!(error.code(), "ERR_BUG_RECURRENCE_TARGET_CLOSED");
    assert_eq!(bug_count(&file), 1, "事务内校验失败，落行整体回滚");
    assert_eq!(revision_count(&file), revisions_before);
}

#[test]
fn update_success_lands_bug_row_and_revision_row_together() {
    let dir = tempfile::tempdir().expect("tempdir");
    let service = open_service(dir.path());
    let file = fx_db_file(dir.path());
    let bug_id = service
        .record_bug(
            &fx_record_input("update target", Some("atomic")),
            &fx_session("fx", "fx"),
        )
        .expect("record")
        .card
        .row
        .id;

    service
        .update_bug(&fx_update(&bug_id), &fx_session("fx", "fx"))
        .expect("update");

    let conn = support::reopen(&file);
    let (summary, revisions): (String, i64) = conn
        .query_row(
            "SELECT summary, (SELECT COUNT(*) FROM project_bug_revisions WHERE bug_id = ?1)
             FROM project_bugs WHERE id = ?1",
            [&bug_id],
            |row| Ok((row.get(0)?, row.get(1)?)),
        )
        .expect("bug row read");
    assert_eq!(summary, "revised atomically");
    assert_eq!(revisions, 1, "成功修订：bug 行与 revisions 行同时在场");
}

#[test]
fn resolve_success_lands_bug_row_and_revision_row_together() {
    let dir = tempfile::tempdir().expect("tempdir");
    let service = open_service(dir.path());
    let file = fx_db_file(dir.path());
    let bug_id = service
        .record_bug(
            &fx_record_input("resolve target", Some("atomic")),
            &fx_session("fx", "fx"),
        )
        .expect("record")
        .card
        .row
        .id;

    service
        .resolve_bug(&fx_fixed(&bug_id), &fx_session("fx", "fx-fixer"))
        .expect("resolve");

    let conn = support::reopen(&file);
    let (status, note): (String, String) = conn
        .query_row(
            "SELECT bug_status, (SELECT note FROM project_bug_revisions WHERE bug_id = ?1)
             FROM project_bugs WHERE id = ?1",
            [&bug_id],
            |row| Ok((row.get(0)?, row.get(1)?)),
        )
        .expect("bug row read");
    assert_eq!(status, "fixed");
    assert!(note.contains("atomic fix"));
}

#[test]
fn update_mid_failure_via_probe_leaves_both_rows_absent() {
    let dir = tempfile::tempdir().expect("tempdir");
    let service = open_service(dir.path());
    let file = fx_db_file(dir.path());
    let bug_id = service
        .record_bug(
            &fx_record_input("probe update target", None),
            &fx_session("fx", "fx"),
        )
        .expect("record")
        .card
        .row
        .id;
    let bugs_before = bug_count(&file);
    assert_eq!(revision_count(&file), 0);

    let mut broken = service;
    broken.set_tx_write_probe(Some(Box::new(|_path| {
        Err(ProjectError::DbOpen("injected update failure".to_owned()))
    })));
    let error = broken
        .update_bug(&fx_update(&bug_id), &fx_session("fx", "fx"))
        .expect_err("injected failure must surface");
    assert_eq!(error.code(), "ERR_DB_OPEN_IO");
    assert_eq!(bug_count(&file), bugs_before, "中途失败两者皆无");
    assert_eq!(revision_count(&file), 0);
}

#[test]
fn resolve_mid_failure_via_probe_leaves_both_rows_absent() {
    let dir = tempfile::tempdir().expect("tempdir");
    let service = open_service(dir.path());
    let file = fx_db_file(dir.path());
    let bug_id = service
        .record_bug(
            &fx_record_input("probe resolve target", None),
            &fx_session("fx", "fx"),
        )
        .expect("record")
        .card
        .row
        .id;
    let bugs_before = bug_count(&file);
    assert_eq!(revision_count(&file), 0);

    let mut broken = service;
    broken.set_tx_write_probe(Some(Box::new(|_path| {
        Err(ProjectError::DbOpen("injected resolve failure".to_owned()))
    })));
    let error = broken
        .resolve_bug(&fx_fixed(&bug_id), &fx_session("fx", "fx"))
        .expect_err("injected failure must surface");
    assert_eq!(error.code(), "ERR_DB_OPEN_IO");
    assert_eq!(bug_count(&file), bugs_before, "中途失败两者皆无");
    assert_eq!(revision_count(&file), 0);
}
