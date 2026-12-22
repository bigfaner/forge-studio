//! 过滤纯函数单元测试（G3 function 档）。

use forge_project::filter::{BugCard, bug_search_keys, matches_search};
use forge_project::repos::{BugRow, BugStatus};

fn row(id: &str, created_at: &str, status: BugStatus) -> BugRow {
    BugRow {
        id: id.to_owned(),
        project_key: "p".to_owned(),
        summary: format!("summary of {id}"),
        bug_desc: format!("desc of {id}"),
        trigger_desc: String::new(),
        expected: String::new(),
        actual: String::new(),
        suspected: None,
        error_type: Some("Timeout".to_owned()),
        bug_status: status,
        commit_hash: None,
        worktree: None,
        branch: None,
        unresolved_reason: None,
        fix_approach: None,
        close_kind: None,
        close_reason: None,
        duplicate_of: None,
        source_task_id: None,
        recurrence_of: None,
        container_slug: None,
        report_session_id: None,
        fix_session_id: None,
        fixer: None,
        reporter: "tester".to_owned(),
        created_at: created_at.to_owned(),
        updated_at: created_at.to_owned(),
    }
}

fn card(id: &str, created_at: &str, status: BugStatus) -> BugCard {
    BugCard {
        row: row(id, created_at, status),
    }
}

#[test]
fn search_keys_cover_required_optional_and_status_fields() {
    let mut c = card("b1", "2026-01-01", BugStatus::Fixed);
    c.row.close_reason = Some("duplicate of B-2".to_owned());
    c.row.duplicate_of = Some("b-2".to_owned());
    c.row.suspected = Some("filter.rs:10".to_owned());

    let keys = bug_search_keys(&c);
    for needle in [
        "summary of b1",
        "desc of b1",
        "fixed",
        "timeout",
        "filter.rs:10",
        "duplicate of B-2",
        "b-2",
    ] {
        assert!(
            matches_search(Some(needle), &keys),
            "search key `{needle}` must match"
        );
    }
}

#[test]
fn empty_search_accepts_all_and_blank_search_is_noop() {
    let keys = vec!["Summary Text".to_owned()];
    assert!(matches_search(None, &keys));
    assert!(matches_search(Some("   "), &keys));
    assert!(matches_search(Some("text"), &keys));
    assert!(matches_search(Some("TEXT"), &keys));
    assert!(!matches_search(Some("absent"), &keys));
}
