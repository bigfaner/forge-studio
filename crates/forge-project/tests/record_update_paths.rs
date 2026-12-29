//! 登记与修订写径：成功路径全量回执、fail-closed 拒收零落库、复发链写径守卫。

mod support;

use forge_infra::ports::{CommandRunner, RunError, RunOutput};
use forge_project::errors::ProjectError;
use forge_project::recurrence::parse_bug_ref;
use forge_project::repos::BugStatus;
use forge_project::revision::BUG_SUMMARY_MAX_CHARS;
use forge_project::service::{
    BugService, RecordBugInput, SessionContext, UNKNOWN_REPORTER, UpdateBugInput,
};
use support::write_fixtures::{
    FX_PROJECT, FixedClock, GitlessRunner, bug_count, fx_bug_types_20, fx_db_file, fx_record_input,
    fx_recurrence_chain, fx_session, list_revision_seqs, open_service, revision_count,
    seed_project_row,
};

fn ok_service(dir: &std::path::Path) -> BugService {
    open_service(dir)
}

fn input(summary: &str) -> RecordBugInput {
    fx_record_input(summary, Some("err-a"))
}

#[cfg(test)]
fn rejection_code<T: std::fmt::Debug>(
    file: &std::path::Path,
    attempt: impl FnOnce() -> Result<T, ProjectError>,
) -> String {
    let bugs_before = bug_count(file);
    let revisions_before = revision_count(file);
    let error = attempt().expect_err("guard must reject");
    assert_eq!(bug_count(file), bugs_before, "bugs count must not change");
    assert_eq!(
        revision_count(file),
        revisions_before,
        "bug_revisions count must not change"
    );
    error.code().to_owned()
}

#[test]
fn record_stores_full_row_with_session_resolved_fields() {
    let dir = tempfile::tempdir().expect("tempdir");
    let service = ok_service(dir.path());
    let result = service
        .record_bug(&input("summary one"), &fx_session("alice", "session-42"))
        .expect("record ok");

    let row = &result.card.row;
    assert_eq!(row.project_key, FX_PROJECT);
    assert_eq!(row.summary, "summary one");
    assert_eq!(row.bug_desc, "desc of summary one");
    assert_eq!(row.trigger_desc, "trigger of summary one");
    assert_eq!(row.expected, "expected of summary one");
    assert_eq!(row.actual, "actual of summary one");
    assert_eq!(row.error_type.as_deref(), Some("err-a"));
    assert_eq!(row.bug_status, BugStatus::Open);
    assert_eq!(row.reporter, "alice");
    assert_eq!(row.report_session_id.as_deref(), Some("session-42"));
    assert_eq!(
        parse_bug_ref(&row.id).as_deref(),
        Some(row.id.as_str()),
        "bug id must be uuid form"
    );
    assert_eq!(row.created_at, row.updated_at);
    assert_eq!(result.error_type_suggestions, vec!["err-a".to_owned()]);
    assert_eq!(bug_count(&fx_db_file(dir.path())), 1);
    assert_eq!(
        revision_count(&fx_db_file(dir.path())),
        0,
        "登记只写 bugs 行"
    );
}

#[test]
fn record_git_identity_falls_back_to_unknown_and_traces() {
    let dir = tempfile::tempdir().expect("tempdir");
    let mut service = BugService::open(
        dir.path(),
        std::sync::Arc::new(GitlessRunner),
        std::sync::Arc::new(FixedClock),
    )
    .expect("open service");
    seed_project_row(&service);
    let traces: std::sync::Arc<std::sync::Mutex<Vec<String>>> = std::sync::Arc::default();
    let sink = std::sync::Arc::clone(&traces);
    service.set_on_git_soft_fail(Some(Box::new(move |message| {
        sink.lock().expect("trace lock").push(message.to_owned());
    })));

    let card = service
        .record_bug(&input("no git"), &SessionContext::default())
        .expect("fail-soft record still succeeds");
    assert_eq!(card.card.row.reporter, UNKNOWN_REPORTER);
    assert_eq!(traces.lock().expect("trace lock").len(), 1, "留痕恰一次");

    let overridden = service
        .record_bug(&input("override"), &fx_session("bob", "s1"))
        .expect("override record");
    assert_eq!(overridden.card.row.reporter, "bob");
}

#[test]
fn record_resolves_reporter_from_real_runner_shape() {
    struct FixedGitRunner;
    impl CommandRunner for FixedGitRunner {
        fn run(
            &self,
            program: &str,
            args: &[&str],
            _cwd: Option<&std::path::Path>,
        ) -> Result<RunOutput, RunError> {
            assert_eq!(program, "git");
            let value = match args {
                ["config", "user.name"] => "carol",
                ["config", "user.email"] => "carol@example.com",
                ["rev-parse", "--abbrev-ref", "HEAD"] => "main",
                ["rev-parse", "HEAD"] => "0123456789abcdef0123456789abcdef01234567",
                _ => panic!("unexpected git args: {args:?}"),
            };
            Ok(RunOutput {
                stdout: format!("{value}\n"),
                stderr: String::new(),
                code: 0,
            })
        }
    }
    let dir = tempfile::tempdir().expect("tempdir");
    let service = BugService::open(
        dir.path(),
        std::sync::Arc::new(FixedGitRunner),
        std::sync::Arc::new(FixedClock),
    )
    .expect("open service");
    seed_project_row(&service);
    let card = service
        .record_bug(&input("git identity"), &SessionContext::default())
        .expect("record");
    assert_eq!(card.card.row.reporter, "carol <carol@example.com>");
    assert_eq!(card.card.row.branch.as_deref(), Some("main"));
    assert_eq!(
        card.card.row.commit_hash.as_deref(),
        Some("0123456789abcdef0123456789abcdef01234567")
    );
}

#[test]
fn record_with_recurrence_of_links_child_to_existing_open_target() {
    let dir = tempfile::tempdir().expect("tempdir");
    let service = ok_service(dir.path());
    let ids = fx_recurrence_chain(&service);
    assert_eq!(ids.len(), 5, "两条链共五条：root1+2 与 root2+1");
}

#[test]
fn suggestions_follow_frequency_with_variant_merge() {
    let dir = tempfile::tempdir().expect("tempdir");
    let service = ok_service(dir.path());
    fx_bug_types_20(&service);
    let result = service
        .record_bug(&input("post fixture"), &fx_session("fx", "fx"))
        .expect("record after fixture");
    let suggestions = &result.error_type_suggestions;
    assert_eq!(suggestions.first().map(String::as_str), Some("timeout"));
    assert_eq!(suggestions.get(1).map(String::as_str), Some("lint"));
    assert!(
        suggestions.iter().any(|label| label == "RustBorrow"),
        "变体归并保留高频原词面"
    );
    assert!(suggestions.len() <= 20, "词表上限 20");
}

#[test]
fn record_rejects_guard_violations_without_writing() {
    let dir = tempfile::tempdir().expect("tempdir");
    let service = ok_service(dir.path());
    let file = fx_db_file(dir.path());

    let long_summary = "字".repeat(BUG_SUMMARY_MAX_CHARS + 1);
    assert_eq!(
        rejection_code(&file, || service
            .record_bug(&input(&long_summary), &fx_session("fx", "fx"))),
        "ERR_BUG_SUMMARY_TOO_LONG"
    );

    for field in ["bug_desc", "trigger_desc", "expected", "actual", "summary"] {
        let mut blank = input("blank probe");
        match field {
            "bug_desc" => blank.bug_desc = "  ".to_owned(),
            "trigger_desc" => blank.trigger_desc = String::new(),
            "expected" => blank.expected = String::new(),
            "actual" => blank.actual = String::new(),
            _ => blank.summary = String::new(),
        }
        assert_eq!(
            rejection_code(&file, || service
                .record_bug(&blank, &fx_session("fx", "fx"))),
            "ERR_BUG_REQUIRED_FIELD_MISSING",
            "field {field}"
        );
    }

    let mut malformed = input("malformed ref");
    malformed.recurrence_of = Some("not-a-uuid".to_owned());
    assert_eq!(
        rejection_code(&file, || service
            .record_bug(&malformed, &fx_session("fx", "fx"))),
        "ERR_BUG_ID_INVALID"
    );

    let mut dangling = input("dangling ref");
    dangling.recurrence_of = Some("aaaaaaaa-aaaa-4aaa-8aaa-aaaaaaaaaaaa".to_owned());
    assert_eq!(
        rejection_code(&file, || service
            .record_bug(&dangling, &fx_session("fx", "fx"))),
        "ERR_BUG_RECURRENCE_TARGET_MISSING"
    );

    assert_eq!(
        rejection_code(&file, || {
            let mut wrong_project = input("wrong project");
            wrong_project.project_key = "missing-project".to_owned();
            service.record_bug(&wrong_project, &fx_session("fx", "fx"))
        }),
        "ERR_PROJECT_KEY_MISSING"
    );
}

#[test]
fn update_replaces_whole_fields_and_writes_revision() {
    let dir = tempfile::tempdir().expect("tempdir");
    let service = ok_service(dir.path());
    let bug_id = service
        .record_bug(&input("original"), &fx_session("fx", "session-a"))
        .expect("record")
        .card
        .row
        .id;

    let card = service
        .update_bug(
            &UpdateBugInput {
                project_key: FX_PROJECT.to_owned(),
                bug_id: bug_id.clone(),
                note: "replace all".to_owned(),
                summary: Some("replaced summary".to_owned()),
                bug_desc: Some("replaced desc".to_owned()),
                trigger_desc: Some("replaced trigger".to_owned()),
                expected: Some("replaced expected".to_owned()),
                actual: Some("replaced actual".to_owned()),
                suspected: Some("new suspect".to_owned()),
                error_type: Some("err-b".to_owned()),
                ..UpdateBugInput::default()
            },
            &fx_session("fx", "session-b"),
        )
        .expect("update");

    assert_eq!(card.row.summary, "replaced summary");
    assert_eq!(card.row.bug_desc, "replaced desc");
    assert_eq!(card.row.trigger_desc, "replaced trigger");
    assert_eq!(card.row.expected, "replaced expected");
    assert_eq!(
        card.row.actual, "actual of original\n\n[2026-01-01T00:00:00+00:00] replaced actual",
        "actual 走带时间戳段落追加，不整体替换"
    );
    assert_eq!(
        card.row.suspected.as_deref(),
        Some("[2026-01-01T00:00:00+00:00] new suspect")
    );
    assert_eq!(card.row.error_type.as_deref(), Some("err-b"));
    assert!(card.row.updated_at >= card.row.created_at);

    let conn = support::reopen(&fx_db_file(dir.path()));
    let (count, fields, note, session): (i64, String, String, Option<String>) = conn
        .query_row(
            "SELECT COUNT(*), fields_changed_json, note, session_id FROM project_bug_revisions WHERE bug_id = ?1",
            [bug_id.as_str()],
            |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?, row.get(3)?)),
        )
        .expect("read revision row");
    assert_eq!(count, 1);
    let fields: Vec<String> = serde_json::from_str(&fields).expect("fields json");
    assert!(fields.contains(&"summary".to_owned()));
    assert!(fields.contains(&"actual".to_owned()));
    assert!(fields.contains(&"error_type".to_owned()));
    assert_eq!(note, "replace all");
    assert_eq!(session.as_deref(), Some("session-b"));
}

#[test]
fn update_appends_timestamped_paragraphs_and_clears_on_empty() {
    let dir = tempfile::tempdir().expect("tempdir");
    let service = ok_service(dir.path());
    let bug_id = service
        .record_bug(&input("append target"), &fx_session("fx", "fx"))
        .expect("record")
        .card
        .row
        .id;
    let base = UpdateBugInput {
        project_key: FX_PROJECT.to_owned(),
        bug_id: bug_id.clone(),
        note: String::new(),
        ..UpdateBugInput::default()
    };

    let first = base.clone();
    service
        .update_bug(
            &UpdateBugInput {
                actual: Some("first finding".to_owned()),
                note: "append 1".to_owned(),
                ..first
            },
            &fx_session("fx", "fx"),
        )
        .expect("append 1");
    let card = service
        .update_bug(
            &UpdateBugInput {
                actual: Some("second finding".to_owned()),
                suspected: Some("suspect one".to_owned()),
                note: "append 2".to_owned(),
                ..base.clone()
            },
            &fx_session("fx", "fx"),
        )
        .expect("append 2");
    assert!(
        card.row
            .actual
            .contains("[2026-01-01T00:00:00+00:00] first finding")
            && card
                .row
                .actual
                .contains("[2026-01-01T00:00:00+00:00] second finding"),
        "旧段保留且各段带时间戳：{:?}",
        card.row.actual
    );
    assert_eq!(
        card.row.suspected.as_deref(),
        Some("[2026-01-01T00:00:00+00:00] suspect one")
    );

    let cleared = service
        .update_bug(
            &UpdateBugInput {
                actual: Some(String::new()),
                suspected: Some(String::new()),
                error_type: Some(String::new()),
                note: "clear all".to_owned(),
                ..base
            },
            &fx_session("fx", "fx"),
        )
        .expect("clear");
    assert_eq!(cleared.row.actual, String::new());
    assert_eq!(cleared.row.suspected, None);
    assert_eq!(cleared.row.error_type, None);

    let conn = support::reopen(&fx_db_file(dir.path()));
    let seqs: Vec<i64> = list_revision_seqs(&conn, &bug_id);
    assert_eq!(seqs, vec![1, 2, 3], "revision_seq 升序");
}

#[test]
fn update_repoints_and_detaches_recurrence_within_guards() {
    let dir = tempfile::tempdir().expect("tempdir");
    let service = ok_service(dir.path());
    let ids = fx_recurrence_chain(&service);
    let file = fx_db_file(dir.path());
    let child2 = &ids[4];

    let card = service
        .update_bug(
            &UpdateBugInput {
                project_key: FX_PROJECT.to_owned(),
                bug_id: child2.clone(),
                note: "repoint to sibling chain".to_owned(),
                recurrence_of: Some(ids[0].clone()),
                ..UpdateBugInput::default()
            },
            &fx_session("fx", "fx"),
        )
        .expect("repoint");
    assert_eq!(card.row.recurrence_of.as_deref(), Some(ids[0].as_str()));

    let detached = service
        .update_bug(
            &UpdateBugInput {
                project_key: FX_PROJECT.to_owned(),
                bug_id: child2.clone(),
                note: "detach".to_owned(),
                recurrence_of: Some(String::new()),
                ..UpdateBugInput::default()
            },
            &fx_session("fx", "fx"),
        )
        .expect("detach");
    assert_eq!(detached.row.recurrence_of, None);

    assert_eq!(
        rejection_code(&file, || {
            service.update_bug(
                &UpdateBugInput {
                    project_key: FX_PROJECT.to_owned(),
                    bug_id: child2.clone(),
                    note: "self ref".to_owned(),
                    recurrence_of: Some(child2.clone()),
                    ..UpdateBugInput::default()
                },
                &fx_session("fx", "fx"),
            )
        }),
        "ERR_BUG_RECURRENCE_SELF_REF"
    );

    let grand1 = ids[2].clone();
    assert_eq!(
        rejection_code(&file, || {
            service.update_bug(
                &UpdateBugInput {
                    project_key: FX_PROJECT.to_owned(),
                    bug_id: ids[0].clone(),
                    note: "would close cycle".to_owned(),
                    recurrence_of: Some(grand1.clone()),
                    ..UpdateBugInput::default()
                },
                &fx_session("fx", "fx"),
            )
        }),
        "ERR_BUG_RECURRENCE_CYCLE"
    );

    assert_eq!(
        rejection_code(&file, || {
            service.update_bug(
                &UpdateBugInput {
                    project_key: FX_PROJECT.to_owned(),
                    bug_id: child2.clone(),
                    note: "missing target".to_owned(),
                    recurrence_of: Some("99999999-9999-4999-8999-999999999999".to_owned()),
                    ..UpdateBugInput::default()
                },
                &fx_session("fx", "fx"),
            )
        }),
        "ERR_BUG_RECURRENCE_TARGET_MISSING"
    );
}

#[test]
fn update_rejects_note_missing_bad_ref_and_cross_project() {
    let dir = tempfile::tempdir().expect("tempdir");
    let service = ok_service(dir.path());
    let bug_id = service
        .record_bug(&input("guarded update"), &fx_session("fx", "fx"))
        .expect("record")
        .card
        .row
        .id;
    let file = fx_db_file(dir.path());
    let session = fx_session("fx", "fx");

    assert_eq!(
        rejection_code(&file, || {
            service.update_bug(
                &UpdateBugInput {
                    project_key: FX_PROJECT.to_owned(),
                    bug_id: bug_id.clone(),
                    note: "   ".to_owned(),
                    summary: Some("renamed".to_owned()),
                    ..UpdateBugInput::default()
                },
                &session,
            )
        }),
        "ERR_BUG_REQUIRED_FIELD_MISSING"
    );

    assert_eq!(
        rejection_code(&file, || {
            service.update_bug(
                &UpdateBugInput {
                    project_key: FX_PROJECT.to_owned(),
                    bug_id: "not-a-uuid".to_owned(),
                    note: "note".to_owned(),
                    ..UpdateBugInput::default()
                },
                &session,
            )
        }),
        "ERR_BUG_ID_INVALID"
    );

    assert_eq!(
        rejection_code(&file, || {
            service.update_bug(
                &UpdateBugInput {
                    project_key: "other-project".to_owned(),
                    bug_id: bug_id.clone(),
                    note: "cross project".to_owned(),
                    ..UpdateBugInput::default()
                },
                &session,
            )
        }),
        "ERR_BUG_NOT_FOUND"
    );

    assert_eq!(
        rejection_code(&file, || {
            service.update_bug(
                &UpdateBugInput {
                    project_key: FX_PROJECT.to_owned(),
                    bug_id: bug_id.clone(),
                    note: "too long summary".to_owned(),
                    summary: Some("字".repeat(BUG_SUMMARY_MAX_CHARS + 1)),
                    ..UpdateBugInput::default()
                },
                &session,
            )
        }),
        "ERR_BUG_SUMMARY_TOO_LONG"
    );
}

#[test]
fn record_rejects_recurrence_of_closed_target_without_writing() {
    let dir = tempfile::tempdir().expect("tempdir");
    let service = ok_service(dir.path());
    let closed_id = service
        .record_bug(&input("closed target"), &fx_session("fx", "fx"))
        .expect("record closed target")
        .card
        .row
        .id;
    let file = fx_db_file(dir.path());
    // 过渡种子：终态行 2.2 时点尚无生产写径（resolve_bug 属 3.1），落地后由 fx_bug_states 替换。
    let conn = support::reopen(&file);
    conn.execute(
        "UPDATE project_bugs SET bug_status = 'closed' WHERE id = ?1",
        [&closed_id],
    )
    .expect("seed closed status");

    let mut refer = input("refers closed");
    refer.recurrence_of = Some(closed_id);
    assert_eq!(
        rejection_code(&file, || service
            .record_bug(&refer, &fx_session("fx", "fx"))),
        "ERR_BUG_RECURRENCE_TARGET_CLOSED"
    );
}

#[test]
fn update_rejects_repoint_to_closed_target_without_writing() {
    let dir = tempfile::tempdir().expect("tempdir");
    let service = ok_service(dir.path());
    let open_id = service
        .record_bug(&input("open bug"), &fx_session("fx", "fx"))
        .expect("record open bug")
        .card
        .row
        .id;
    let closed_id = service
        .record_bug(&input("closed target"), &fx_session("fx", "fx"))
        .expect("record closed target")
        .card
        .row
        .id;
    let file = fx_db_file(dir.path());
    let conn = support::reopen(&file);
    conn.execute(
        "UPDATE project_bugs SET bug_status = 'closed' WHERE id = ?1",
        [&closed_id],
    )
    .expect("seed closed status");

    assert_eq!(
        rejection_code(&file, || {
            service.update_bug(
                &UpdateBugInput {
                    project_key: FX_PROJECT.to_owned(),
                    bug_id: open_id.clone(),
                    note: "repoint to closed".to_owned(),
                    recurrence_of: Some(closed_id.clone()),
                    ..UpdateBugInput::default()
                },
                &fx_session("fx", "fx"),
            )
        }),
        "ERR_BUG_RECURRENCE_TARGET_CLOSED"
    );
}

#[test]
fn update_rejects_terminal_row_revision_without_revision_row() {
    let dir = tempfile::tempdir().expect("tempdir");
    let service = ok_service(dir.path());
    let fixed_id = service
        .record_bug(&input("fixed bug"), &fx_session("fx", "fx"))
        .expect("record fixed bug")
        .card
        .row
        .id;
    let file = fx_db_file(dir.path());
    let conn = support::reopen(&file);
    conn.execute(
        "UPDATE project_bugs SET bug_status = 'fixed' WHERE id = ?1",
        [&fixed_id],
    )
    .expect("seed fixed status");

    assert_eq!(
        rejection_code(&file, || {
            service.update_bug(
                &UpdateBugInput {
                    project_key: FX_PROJECT.to_owned(),
                    bug_id: fixed_id.clone(),
                    note: "must not edit terminal row".to_owned(),
                    summary: Some("edited".to_owned()),
                    ..UpdateBugInput::default()
                },
                &fx_session("fx", "fx"),
            )
        }),
        "ERR_BUG_NOT_OPEN"
    );
}

#[test]
fn update_rejects_two_node_cycle_a_to_b_to_a() {
    let dir = tempfile::tempdir().expect("tempdir");
    let service = ok_service(dir.path());
    let ids = fx_recurrence_chain(&service);
    let file = fx_db_file(dir.path());
    let root1 = &ids[0];
    let child1 = &ids[1];

    assert_eq!(
        rejection_code(&file, || {
            service.update_bug(
                &UpdateBugInput {
                    project_key: FX_PROJECT.to_owned(),
                    bug_id: root1.clone(),
                    note: "would close two-node cycle".to_owned(),
                    recurrence_of: Some(child1.clone()),
                    ..UpdateBugInput::default()
                },
                &fx_session("fx", "fx"),
            )
        }),
        "ERR_BUG_RECURRENCE_CYCLE"
    );
}

#[test]
fn busy_write_surfaces_typed_busy_code_and_keeps_state() {
    let dir = tempfile::tempdir().expect("tempdir");
    let service = ok_service(dir.path());
    service
        .record_bug(&input("busy probe"), &fx_session("fx", "fx"))
        .expect("record");
    let file = fx_db_file(dir.path());
    let bugs_before = bug_count(&file);
    let revisions_before = revision_count(&file);

    let conn = support::reopen(&file);
    conn.execute_batch("BEGIN IMMEDIATE")
        .expect("hold write lock");
    let error = service
        .record_bug(&input("blocked write"), &fx_session("fx", "fx"))
        .expect_err("busy write must fail while lock is held");
    assert_eq!(error.code(), "ERR_DB_BUSY");
    drop(conn);
    assert_eq!(bug_count(&file), bugs_before);
    assert_eq!(revision_count(&file), revisions_before);
}
