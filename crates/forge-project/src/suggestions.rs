use std::collections::BTreeMap;

use crate::repos::BugRow;

#[must_use]
pub fn error_type_suggestions(rows: &[BugRow], limit: usize) -> Vec<String> {
    let mut faces_by_key: BTreeMap<String, BTreeMap<String, usize>> = BTreeMap::new();
    for row in rows {
        if let Some(label) = row
            .error_type
            .as_deref()
            .map(str::trim)
            .filter(|l| !l.is_empty())
        {
            *faces_by_key
                .entry(normalized_key(label))
                .or_default()
                .entry(label.to_owned())
                .or_insert(0) += 1;
        }
    }

    let mut groups: Vec<(usize, String)> = faces_by_key
        .into_values()
        .filter_map(dominant_face)
        .collect();
    groups.sort_by(|a, b| b.0.cmp(&a.0).then_with(|| a.1.cmp(&b.1)));
    groups
        .into_iter()
        .take(limit)
        .map(|(_, face)| face)
        .collect()
}

fn dominant_face(faces: BTreeMap<String, usize>) -> Option<(usize, String)> {
    let mut best: Option<(usize, String)> = None;
    for (face, count) in faces {
        let wins = match &best {
            Some((best_count, best_face)) => {
                count > *best_count || (count == *best_count && *best_face > face)
            }
            None => true,
        };
        if wins {
            best = Some((count, face));
        }
    }
    best
}

fn normalized_key(label: &str) -> String {
    label
        .chars()
        .filter(|c| !matches!(c, '-' | '_' | '/' | ' '))
        .flat_map(char::to_lowercase)
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::repos::BugStatus;

    fn typed_row(error_type: &str) -> BugRow {
        BugRow {
            id: format!("{:032x}", error_type.len()),
            project_key: "p".to_owned(),
            summary: "s".to_owned(),
            bug_desc: String::new(),
            trigger_desc: String::new(),
            expected: String::new(),
            actual: String::new(),
            suspected: None,
            error_type: Some(error_type.to_owned()),
            bug_status: BugStatus::Open,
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
            created_at: "2026-01-01T00:00:00Z".to_owned(),
            updated_at: "2026-01-01T00:00:00Z".to_owned(),
        }
    }

    fn untyped_row() -> BugRow {
        let mut row = typed_row("placeholder");
        row.id = "feedface-feed-4ace-8ace-feedfeedfeed".to_owned();
        row.error_type = None;
        row
    }

    fn suggestions_of(labels: &[&str]) -> Vec<String> {
        let rows: Vec<BugRow> = labels.iter().map(|l| typed_row(l)).collect();
        error_type_suggestions(&rows, 20)
    }

    #[test]
    fn empty_rows_and_missing_labels_yield_no_suggestions() {
        assert_eq!(error_type_suggestions(&[], 20), Vec::<String>::new());
        let rows = vec![untyped_row(), untyped_row()];
        assert_eq!(error_type_suggestions(&rows, 20), Vec::<String>::new());
    }

    #[test]
    fn blank_labels_are_ignored() {
        assert_eq!(suggestions_of(&["", "   "]), Vec::<String>::new());
        assert_eq!(suggestions_of(&[" lint "]), vec!["lint"]);
    }

    #[test]
    fn single_label_is_returned_verbatim() {
        assert_eq!(suggestions_of(&["timeout"]), vec!["timeout"]);
    }

    #[test]
    fn orders_by_frequency_descending() {
        let labels = ["lint", "timeout", "timeout", "lint", "timeout"];
        assert_eq!(suggestions_of(&labels), vec!["timeout", "lint"]);
    }

    #[test]
    fn breaks_frequency_ties_by_face_ascending() {
        assert_eq!(suggestions_of(&["beta", "alpha"]), vec!["alpha", "beta"]);
    }

    #[test]
    fn merges_case_and_separator_variants_keeping_high_frequency_face() {
        let labels = ["rust-borrow", "RustBorrow", "RustBorrow", "rustBorrow"];
        assert_eq!(suggestions_of(&labels), vec!["RustBorrow"]);
        assert_eq!(suggestions_of(&["time_out", "timeout"]), vec!["time_out"]);
    }

    #[test]
    fn merged_variant_tie_picks_lexicographically_smaller_face() {
        assert_eq!(suggestions_of(&["Timeout", "timeout"]), vec!["Timeout"]);
    }

    #[test]
    fn limit_truncates_result() {
        let labels = ["a", "b", "c"];
        assert_eq!(suggestions_of(&labels), vec!["a", "b", "c"]);
        let rows: Vec<BugRow> = labels.iter().map(|l| typed_row(l)).collect();
        let two = error_type_suggestions(&rows, 2);
        assert_eq!(two, vec!["a", "b"]);
        assert_eq!(error_type_suggestions(&rows, 0), Vec::<String>::new());
    }
}
