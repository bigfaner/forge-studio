//! 修订 patch 构建纯函数单元测试（G1 修订语义的纯函数面）。

use forge_project::revision::{
    RecurrencePatch, append_field, recurrence_patch, replace_field, summary_exceeds_limit,
};

#[test]
fn summary_limit_is_char_counted() {
    assert!(!summary_exceeds_limit("a".repeat(50).as_str()));
    assert!(summary_exceeds_limit("字".repeat(51).as_str()));
    assert!(!summary_exceeds_limit("字".repeat(50).as_str()));
}

#[test]
fn replace_field_reports_change_only_on_difference() {
    assert_eq!(replace_field("old", Some("new")), Some("new".to_owned()));
    assert_eq!(replace_field("old", Some("old")), None);
    assert_eq!(replace_field("old", None::<&str>), None);
    assert_eq!(replace_field("old", Some("")), Some(String::new()));
}

#[test]
fn append_field_adds_timestamped_paragraph_keeping_history() {
    let out = append_field("first note", Some("second"), "2026-12-20T10:00:00Z").expect("changed");
    assert_eq!(out, "first note\n\n[2026-12-20T10:00:00Z] second");
}

#[test]
fn append_field_on_empty_current_starts_the_paragraph() {
    let out = append_field("", Some("first"), "t0").expect("changed");
    assert_eq!(out, "[t0] first");
}

#[test]
fn append_field_empty_string_clears_and_is_idempotent_on_empty() {
    assert_eq!(append_field("history", Some(""), "t1"), Some(String::new()));
    assert_eq!(append_field("", Some(""), "t1"), None);
    assert_eq!(append_field("history", None::<&str>, "t1"), None);
}

#[test]
fn recurrence_patch_has_three_states() {
    assert_eq!(recurrence_patch(None), RecurrencePatch::Unchanged);
    assert_eq!(recurrence_patch(Some("")), RecurrencePatch::Detach);
    assert_eq!(
        recurrence_patch(Some("bug-9")),
        RecurrencePatch::Repoint("bug-9".to_owned())
    );
}
