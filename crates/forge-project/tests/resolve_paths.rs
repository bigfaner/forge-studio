//! 终态回填三径合一：一次性不可逆、必填互斥 fail-closed、二次终态 typed 拒、
//! 终态后 recurrence_of 冻结、同事务 revisions 与失败注入缝。

mod support;

use forge_project::errors::ProjectError;
use forge_project::repos::{BugStatus, CloseKind};
use forge_project::service::{BugOutcome, ResolveBugInput};
use support::write_fixtures::{
    FX_PROJECT, fx_db_file, fx_record_input, fx_recurrence_chain, fx_session, open_service,
};

fn fx_resolve(bug_id: &str, outcome: BugOutcome) -> ResolveBugInput {
    ResolveBugInput {
        project_key: FX_PROJECT.to_owned(),
        bug_id: bug_id.to_owned(),
        outcome,
        commit_hash: None,
        fix_approach: None,
        unresolved_reason: None,
        close_kind: None,
        close_reason: None,
        duplicate_of: None,
    }
}

fn fx_fixed(bug_id: &str) -> ResolveBugInput {
    ResolveBugInput {
        commit_hash: Some("a".repeat(40)),
        fix_approach: Some("minimal fix applied".to_owned()),
        ..fx_resolve(bug_id, BugOutcome::Fixed)
    }
}

fn fx_unresolved(bug_id: &str) -> ResolveBugInput {
    ResolveBugInput {
        unresolved_reason: Some("cannot reproduce".to_owned()),
        ..fx_resolve(bug_id, BugOutcome::Unresolved)
    }
}

fn fx_closed(bug_id: &str, kind: CloseKind) -> ResolveBugInput {
    ResolveBugInput {
        close_kind: Some(kind),
        close_reason: Some("not a defect".to_owned()),
        ..fx_resolve(bug_id, BugOutcome::Closed)
    }
}

#[cfg(test)]
fn rejection_code<T: std::fmt::Debug>(attempt: impl FnOnce() -> Result<T, ProjectError>) -> String {
    let error = attempt().expect_err("guard must reject");
    error.code().to_owned()
}

#[cfg(test)]
fn db_status(file: &std::path::Path, bug_id: &str) -> String {
    let conn = support::reopen(file);
    conn.query_row(
        "SELECT bug_status FROM project_bugs WHERE id = ?1",
        [bug_id],
        |row| row.get::<_, String>(0),
    )
    .expect("status query")
}

#[cfg(test)]
fn db_scalar(file: &std::path::Path, sql: &str) -> i64 {
    support::reopen(file)
        .query_row(sql, [], |row| row.get(0))
        .expect("scalar query")
}

#[test]
fn resolve_fixed_backfills_columns_and_writes_revision() {
    let dir = tempfile::tempdir().expect("tempdir");
    let service = open_service(dir.path());
    let bug_id = service
        .record_bug(
            &fx_record_input("fixed target", Some("err")),
            &fx_session("fx", "fx"),
        )
        .expect("record")
        .card
        .row
        .id;
    let file = fx_db_file(dir.path());

    let card = service
        .resolve_bug(&fx_fixed(&bug_id), &fx_session("fixer-1", "fix-session-9"))
        .expect("resolve fixed");

    let row = &card.row;
    assert_eq!(row.bug_status, BugStatus::Fixed);
    assert_eq!(row.commit_hash.as_deref(), Some("a".repeat(40).as_str()));
    assert_eq!(row.fix_approach.as_deref(), Some("minimal fix applied"));
    assert_eq!(row.unresolved_reason, None);
    assert_eq!(row.close_kind, None);
    assert_eq!(row.close_reason, None);
    assert_eq!(row.fix_session_id.as_deref(), Some("fix-session-9"));
    assert_eq!(row.fixer.as_deref(), Some("fixer-1"));
    assert_eq!(
        db_scalar(&file, "SELECT COUNT(*) FROM project_bug_revisions"),
        1
    );
    let conn = support::reopen(&file);
    let (fields, note): (String, String) = conn
        .query_row(
            "SELECT fields_changed_json, note FROM project_bug_revisions WHERE bug_id = ?1",
            [&bug_id],
            |row| Ok((row.get(0)?, row.get(1)?)),
        )
        .expect("revision row");
    assert!(fields.contains("bug_status"));
    assert!(fields.contains("commit_hash"));
    assert!(note.contains("minimal fix applied"));
}

#[test]
fn resolve_unresolved_and_closed_backfill_own_columns_only() {
    let dir = tempfile::tempdir().expect("tempdir");
    let service = open_service(dir.path());
    let u_id = service
        .record_bug(
            &fx_record_input("unresolved target", None),
            &fx_session("fx", "fx"),
        )
        .expect("record")
        .card
        .row
        .id;
    let c_id = service
        .record_bug(
            &fx_record_input("closed target", None),
            &fx_session("fx", "fx"),
        )
        .expect("record")
        .card
        .row
        .id;

    let u_card = service
        .resolve_bug(&fx_unresolved(&u_id), &fx_session("fx", "fx"))
        .expect("resolve unresolved");
    assert_eq!(u_card.row.bug_status, BugStatus::Unresolved);
    assert_eq!(
        u_card.row.unresolved_reason.as_deref(),
        Some("cannot reproduce")
    );
    assert_eq!(u_card.row.commit_hash, None);

    let c_card = service
        .resolve_bug(
            &fx_closed(&c_id, CloseKind::NotABug),
            &fx_session("fx", "fx"),
        )
        .expect("resolve closed");
    assert_eq!(c_card.row.bug_status, BugStatus::Closed);
    assert_eq!(c_card.row.close_kind, Some(CloseKind::NotABug));
    assert_eq!(c_card.row.close_reason.as_deref(), Some("not a defect"));
    assert_eq!(c_card.row.unresolved_reason, None);
}

#[test]
fn resolve_duplicate_backfills_target_reference() {
    let dir = tempfile::tempdir().expect("tempdir");
    let service = open_service(dir.path());
    let dup_id = service
        .record_bug(
            &fx_record_input("dup target", None),
            &fx_session("fx", "fx"),
        )
        .expect("record dup target")
        .card
        .row
        .id;
    let bug_id = service
        .record_bug(
            &fx_record_input("duplicate marker", None),
            &fx_session("fx", "fx"),
        )
        .expect("record")
        .card
        .row
        .id;

    let input = ResolveBugInput {
        duplicate_of: Some(dup_id.clone()),
        ..fx_closed(&bug_id, CloseKind::Duplicate)
    };
    let card = service
        .resolve_bug(&input, &fx_session("fx", "fx"))
        .expect("resolve duplicate");
    assert_eq!(card.row.duplicate_of.as_deref(), Some(dup_id.as_str()));
}

#[test]
fn resolve_missing_required_fields_are_typed_and_zero_write() {
    let dir = tempfile::tempdir().expect("tempdir");
    let service = open_service(dir.path());
    let f_id = service
        .record_bug(
            &fx_record_input("fixed case", None),
            &fx_session("fx", "fx"),
        )
        .expect("record")
        .card
        .row
        .id;
    let u_id = service
        .record_bug(
            &fx_record_input("unresolved case", None),
            &fx_session("fx", "fx"),
        )
        .expect("record")
        .card
        .row
        .id;
    let c_id = service
        .record_bug(
            &fx_record_input("closed case", None),
            &fx_session("fx", "fx"),
        )
        .expect("record")
        .card
        .row
        .id;
    let file = fx_db_file(dir.path());

    let mut no_hash = fx_fixed(&f_id);
    no_hash.commit_hash = None;
    let mut blank_approach = fx_fixed(&f_id);
    blank_approach.fix_approach = Some("   ".to_owned());
    let mut no_reason = fx_unresolved(&u_id);
    no_reason.unresolved_reason = None;
    let mut no_kind = fx_closed(&c_id, CloseKind::NotABug);
    no_kind.close_kind = None;
    let mut no_close_reason = fx_closed(&c_id, CloseKind::NotABug);
    no_close_reason.close_reason = None;
    let mut no_dup_target = fx_closed(&f_id, CloseKind::Duplicate);
    no_dup_target.duplicate_of = None;

    for attempt in [
        no_hash,
        blank_approach,
        no_reason,
        no_kind,
        no_close_reason,
        no_dup_target,
    ] {
        let code = rejection_code(|| service.resolve_bug(&attempt, &fx_session("fx", "fx")));
        assert_eq!(code, "ERR_BUG_RESOLUTION_FIELD_MISSING");
    }

    assert_eq!(db_status(&file, &f_id), "open");
    assert_eq!(db_status(&file, &u_id), "open");
    assert_eq!(db_status(&file, &c_id), "open");
    assert_eq!(
        db_scalar(&file, "SELECT COUNT(*) FROM project_bug_revisions"),
        0
    );
}

#[test]
fn resolve_rejects_foreign_and_conflicting_columns_fail_closed() {
    let dir = tempfile::tempdir().expect("tempdir");
    let service = open_service(dir.path());
    let f_id = service
        .record_bug(
            &fx_record_input("foreign fixed", None),
            &fx_session("fx", "fx"),
        )
        .expect("record")
        .card
        .row
        .id;
    let u_id = service
        .record_bug(
            &fx_record_input("foreign unresolved", None),
            &fx_session("fx", "fx"),
        )
        .expect("record")
        .card
        .row
        .id;
    let file = fx_db_file(dir.path());

    let mut foreign_on_fixed = fx_fixed(&f_id);
    foreign_on_fixed.close_kind = Some(CloseKind::WontFix);
    assert_eq!(
        rejection_code(|| service.resolve_bug(&foreign_on_fixed, &fx_session("fx", "fx"))),
        "ERR_BUG_RESOLUTION_FIELD_CONFLICT"
    );

    let mut foreign_on_unresolved = fx_unresolved(&u_id);
    foreign_on_unresolved.commit_hash = Some("a".repeat(40));
    assert_eq!(
        rejection_code(|| service.resolve_bug(&foreign_on_unresolved, &fx_session("fx", "fx"))),
        "ERR_BUG_RESOLUTION_FIELD_CONFLICT"
    );

    assert_eq!(db_status(&file, &f_id), "open");
    assert_eq!(db_status(&file, &u_id), "open");
    assert_eq!(
        db_scalar(&file, "SELECT COUNT(*) FROM project_bug_revisions"),
        0
    );
}

#[test]
fn resolve_rejects_short_and_uppercase_commit_hash_with_typed_code() {
    let dir = tempfile::tempdir().expect("tempdir");
    let service = open_service(dir.path());
    let bug_id = service
        .record_bug(
            &fx_record_input("hash guard", None),
            &fx_session("fx", "fx"),
        )
        .expect("record")
        .card
        .row
        .id;
    let file = fx_db_file(dir.path());

    let mut short = fx_fixed(&bug_id);
    short.commit_hash = Some("abc123".to_owned());
    assert_eq!(
        rejection_code(|| service.resolve_bug(&short, &fx_session("fx", "fx"))),
        "ERR_BUG_COMMIT_HASH_INVALID"
    );

    let mut upper = fx_fixed(&bug_id);
    upper.commit_hash = Some("A".repeat(40));
    assert_eq!(
        rejection_code(|| service.resolve_bug(&upper, &fx_session("fx", "fx"))),
        "ERR_BUG_COMMIT_HASH_INVALID"
    );

    assert_eq!(db_status(&file, &bug_id), "open");
    assert_eq!(
        db_scalar(&file, "SELECT COUNT(*) FROM project_bug_revisions"),
        0
    );
}

#[test]
fn resolve_duplicate_target_guards_are_typed() {
    let dir = tempfile::tempdir().expect("tempdir");
    let service = open_service(dir.path());
    let closed_id = service
        .record_bug(
            &fx_record_input("closed dup target", None),
            &fx_session("fx", "fx"),
        )
        .expect("record")
        .card
        .row
        .id;
    let bug_id = service
        .record_bug(
            &fx_record_input("dup marker", None),
            &fx_session("fx", "fx"),
        )
        .expect("record")
        .card
        .row
        .id;
    let file = fx_db_file(dir.path());
    service
        .resolve_bug(
            &fx_closed(&closed_id, CloseKind::WontFix),
            &fx_session("fx", "fx"),
        )
        .expect("close target");

    let to_closed = ResolveBugInput {
        duplicate_of: Some(closed_id),
        ..fx_closed(&bug_id, CloseKind::Duplicate)
    };
    assert_eq!(
        rejection_code(|| service.resolve_bug(&to_closed, &fx_session("fx", "fx"))),
        "ERR_BUG_DUPLICATE_TARGET_CLOSED"
    );

    let to_self = ResolveBugInput {
        duplicate_of: Some(bug_id.clone()),
        ..fx_closed(&bug_id, CloseKind::Duplicate)
    };
    assert_eq!(
        rejection_code(|| service.resolve_bug(&to_self, &fx_session("fx", "fx"))),
        "ERR_BUG_DUPLICATE_SELF_REF"
    );

    let to_missing = ResolveBugInput {
        duplicate_of: Some("99999999-9999-4999-8999-999999999999".to_owned()),
        ..fx_closed(&bug_id, CloseKind::Duplicate)
    };
    assert_eq!(
        rejection_code(|| service.resolve_bug(&to_missing, &fx_session("fx", "fx"))),
        "ERR_BUG_DUPLICATE_TARGET_MISSING"
    );

    assert_eq!(db_status(&file, &bug_id), "open");
    assert_eq!(
        db_scalar(
            &file,
            &format!("SELECT COUNT(*) FROM project_bug_revisions WHERE bug_id = '{bug_id}'")
        ),
        0
    );
}

#[test]
fn second_resolve_is_typed_rejected_and_zero_write() {
    let dir = tempfile::tempdir().expect("tempdir");
    let service = open_service(dir.path());
    let bug_id = service
        .record_bug(
            &fx_record_input("twice resolved", None),
            &fx_session("fx", "fx"),
        )
        .expect("record")
        .card
        .row
        .id;
    let file = fx_db_file(dir.path());
    service
        .resolve_bug(&fx_fixed(&bug_id), &fx_session("fx", "fx"))
        .expect("first resolve");
    let bugs_before = db_scalar(&file, "SELECT COUNT(*) FROM project_bugs");
    let revisions_before = db_scalar(&file, "SELECT COUNT(*) FROM project_bug_revisions");

    assert_eq!(
        rejection_code(|| service.resolve_bug(&fx_fixed(&bug_id), &fx_session("fx", "fx"))),
        "ERR_BUG_NOT_OPEN"
    );
    assert_eq!(
        db_scalar(&file, "SELECT COUNT(*) FROM project_bugs"),
        bugs_before
    );
    assert_eq!(
        db_scalar(&file, "SELECT COUNT(*) FROM project_bug_revisions"),
        revisions_before
    );
}

#[test]
fn recurrence_of_is_frozen_after_terminal_state() {
    let dir = tempfile::tempdir().expect("tempdir");
    let service = open_service(dir.path());
    let ids = fx_recurrence_chain(&service);
    let root1 = &ids[0];
    let child1 = &ids[1];
    let file = fx_db_file(dir.path());
    service
        .resolve_bug(&fx_unresolved(child1), &fx_session("fx", "fx"))
        .expect("resolve child1");

    let conn = support::reopen(&file);
    let frozen: String = conn
        .query_row(
            "SELECT recurrence_of FROM project_bugs WHERE id = ?1",
            [child1],
            |row| row.get(0),
        )
        .expect("frozen recurrence_of");
    assert_eq!(frozen, *root1);

    assert_eq!(
        rejection_code(|| {
            service.update_bug(
                &forge_project::service::UpdateBugInput {
                    project_key: FX_PROJECT.to_owned(),
                    bug_id: child1.clone(),
                    note: "try repoint after terminal".to_owned(),
                    recurrence_of: Some(root1.clone()),
                    ..forge_project::service::UpdateBugInput::default()
                },
                &fx_session("fx", "fx"),
            )
        }),
        "ERR_BUG_NOT_OPEN"
    );

    let still: String = support::reopen(&file)
        .query_row(
            "SELECT recurrence_of FROM project_bugs WHERE id = ?1",
            [child1],
            |row| row.get(0),
        )
        .expect("recurrence_of after rejected repoint");
    assert_eq!(still, *root1);
}

#[test]
fn injected_failure_mid_write_leaves_bugs_and_revisions_both_absent() {
    let dir = tempfile::tempdir().expect("tempdir");
    let service = open_service(dir.path());
    let bug_id = service
        .record_bug(
            &fx_record_input("injection target", None),
            &fx_session("fx", "fx"),
        )
        .expect("record")
        .card
        .row
        .id;
    let file = fx_db_file(dir.path());

    let mut broken = service;
    broken.set_tx_write_probe(Some(Box::new(|_path| {
        Err(ProjectError::DbOpen(
            "injected mid-write failure".to_owned(),
        ))
    })));
    let error = broken
        .resolve_bug(&fx_fixed(&bug_id), &fx_session("fx", "fx"))
        .expect_err("injected failure must surface");
    assert_eq!(error.code(), "ERR_DB_OPEN_IO");
    assert_eq!(db_status(&file, &bug_id), "open", "中途失败两者皆无");
    assert_eq!(
        db_scalar(&file, "SELECT COUNT(*) FROM project_bug_revisions"),
        0
    );
}
