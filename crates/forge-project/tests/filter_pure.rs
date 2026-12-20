//! 过滤 / 排序 / 分页纯函数单元测试（G3 function 档）。

use forge_project::filter::{
    BugCard, BugListPage, ListSort, bug_search_keys, matches_search, matches_status, page_window,
    sort_bugs, total_of,
};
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

#[test]
fn status_intersection_empty_set_matches_all() {
    assert!(matches_status(BugStatus::Closed, &[]));
    assert!(!matches_status(
        BugStatus::Open,
        &[BugStatus::Fixed, BugStatus::Unresolved]
    ));
    assert!(!matches_status(BugStatus::Closed, &[BugStatus::Open]));
}

#[test]
fn active_sort_puts_open_first_then_newest_first() {
    let cards = vec![
        card("t1", "2026-01-01", BugStatus::Fixed),
        card("o1", "2026-01-02", BugStatus::Open),
        card("t2", "2026-01-03", BugStatus::Closed),
        card("o2", "2026-01-04", BugStatus::Open),
    ];
    let sorted = sort_bugs(cards, ListSort::Active);
    let ids: Vec<&str> = sorted.iter().map(|c| c.row.id.as_str()).collect();
    assert_eq!(ids, ["o2", "o1", "t2", "t1"]);
}

#[test]
fn created_sort_is_newest_first_with_id_tiebreak() {
    let cards = vec![
        card("a", "2026-01-01", BugStatus::Open),
        card("b", "2026-01-02", BugStatus::Fixed),
        card("c", "2026-01-01", BugStatus::Open),
    ];
    let sorted = sort_bugs(cards, ListSort::Created);
    let ids: Vec<&str> = sorted.iter().map(|c| c.row.id.as_str()).collect();
    assert_eq!(ids, ["b", "c", "a"]);
}

#[test]
fn page_window_offsets_beyond_total_yield_empty_page() {
    assert_eq!(page_window(0, Some(2), 5), (0, 2));
    assert_eq!(page_window(4, Some(2), 5), (4, 1));
    assert_eq!(page_window(0, None, 5), (0, 5));
    assert_eq!(page_window(5, Some(2), 5), (5, 0));
    assert_eq!(page_window(9, None, 5), (5, 0));
    assert_eq!(page_window(0, Some(0), 5), (0, 0));
}

#[test]
fn total_is_filtered_count_only() {
    let page = BugListPage {
        cards: Vec::new(),
        total: total_of(7),
    };
    assert_eq!(page.total, 7);
    assert_eq!(total_of(0), 0);
}
