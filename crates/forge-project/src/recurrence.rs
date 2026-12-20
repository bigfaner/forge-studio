use std::collections::HashSet;

use crate::repos::BugRow;

pub const RECURRENCE_CYCLE_MAX_DEPTH: usize = 256;

const UUID_DASH_POSITIONS: [usize; 4] = [8, 13, 18, 23];

#[must_use]
pub fn parse_bug_ref(s: &str) -> Option<String> {
    let trimmed = s.trim();
    if trimmed.len() != 36 {
        return None;
    }
    for (i, &b) in trimmed.as_bytes().iter().enumerate() {
        let ok = if UUID_DASH_POSITIONS.contains(&i) {
            b == b'-'
        } else {
            b.is_ascii_hexdigit()
        };
        if !ok {
            return None;
        }
    }
    Some(trimmed.to_owned())
}

#[must_use]
pub fn detect_recurrence_cycle(rows: &[BugRow], self_id: &str, new_recurrence_of: &str) -> bool {
    let mut visited: HashSet<&str> = HashSet::new();
    let mut current = new_recurrence_of;
    for _ in 0..RECURRENCE_CYCLE_MAX_DEPTH {
        if current == self_id {
            return true;
        }
        if !visited.insert(current) {
            return true;
        }
        let Some(row) = rows.iter().find(|r| r.id == current) else {
            return false;
        };
        match row.recurrence_of.as_deref() {
            Some(parent) => current = parent,
            None => return false,
        }
    }
    true
}

pub struct ChainProjection {
    pub entries: Vec<BugRow>,
    pub current_index: usize,
    pub length: usize,
    pub root_bug_id: String,
}

impl std::fmt::Debug for ChainProjection {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("ChainProjection")
            .field(
                "entry_ids",
                &self.entries.iter().map(|r| &r.id).collect::<Vec<_>>(),
            )
            .field("current_index", &self.current_index)
            .field("length", &self.length)
            .field("root_bug_id", &self.root_bug_id)
            .finish()
    }
}

#[must_use]
pub fn build_bug_chain_context(rows: &[BugRow], bug_id: &str) -> Option<ChainProjection> {
    let mut visited: HashSet<&str> = HashSet::new();
    let mut ancestors: Vec<BugRow> = Vec::new();

    let mut cursor = bug_id;
    loop {
        let row = rows.iter().find(|r| r.id == cursor)?;
        if !visited.insert(row.id.as_str()) {
            return None;
        }
        ancestors.push(row.clone());
        match row.recurrence_of.as_deref() {
            Some(parent) => cursor = parent,
            None => break,
        }
    }
    ancestors.reverse();

    let mut descendants: Vec<BugRow> = Vec::new();
    let mut frontier = vec![bug_id];
    while let Some(current) = frontier.pop() {
        for row in rows
            .iter()
            .filter(|r| r.recurrence_of.as_deref() == Some(current))
        {
            if !visited.insert(row.id.as_str()) {
                continue;
            }
            frontier.push(row.id.as_str());
            descendants.push(row.clone());
        }
    }

    if ancestors.len() == 1 && descendants.is_empty() {
        return None;
    }

    let mut entries = ancestors;
    entries.append(&mut descendants);
    entries.sort_by(|a, b| {
        (a.created_at.as_str(), a.id.as_str()).cmp(&(b.created_at.as_str(), b.id.as_str()))
    });
    let current_index = entries.iter().position(|r| r.id == bug_id)?;
    let root_bug_id = entries[0].id.clone();
    let length = entries.len();
    Some(ChainProjection {
        entries,
        current_index,
        length,
        root_bug_id,
    })
}

#[must_use]
pub fn full_edge_count(rows: &[BugRow], id: &str) -> usize {
    let mut edges = 0;
    let mut cursor = id;
    for _ in 0..RECURRENCE_CYCLE_MAX_DEPTH {
        let Some(row) = rows.iter().find(|r| r.id == cursor) else {
            return edges;
        };
        match row.recurrence_of.as_deref() {
            Some(parent) => {
                cursor = parent;
                edges += 1;
            }
            None => return edges,
        }
    }
    edges
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::repos::BugStatus;

    const A: &str = "aaaaaaaa-aaaa-4aaa-8aaa-aaaaaaaaaaaa";
    const B: &str = "bbbbbbbb-bbbb-4bbb-8bbb-bbbbbbbbbbbb";
    const C: &str = "cccccccc-cccc-4ccc-8ccc-cccccccccccc";
    const D: &str = "dddddddd-dddd-4ddd-8ddd-dddddddddddd";

    fn row(id: &str, recurrence_of: Option<&str>, created_at: &str) -> BugRow {
        row_with_status(id, recurrence_of, created_at, BugStatus::Open)
    }

    fn row_with_status(
        id: &str,
        recurrence_of: Option<&str>,
        created_at: &str,
        status: BugStatus,
    ) -> BugRow {
        BugRow {
            id: id.to_owned(),
            project_key: "p".to_owned(),
            summary: format!("bug {id}"),
            bug_desc: String::new(),
            trigger_desc: String::new(),
            expected: String::new(),
            actual: String::new(),
            suspected: None,
            error_type: None,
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
            recurrence_of: recurrence_of.map(str::to_owned),
            container_slug: None,
            report_session_id: None,
            fix_session_id: None,
            fixer: None,
            reporter: "tester".to_owned(),
            created_at: created_at.to_owned(),
            updated_at: created_at.to_owned(),
        }
    }

    fn owned_row(id: &str, recurrence_of: Option<&str>) -> BugRow {
        row_with_status(id, recurrence_of, "2026-01-01T00:00:00Z", BugStatus::Open)
    }

    fn tail_id(index: u32) -> String {
        format!("{index:032x}")
    }

    fn chain() -> Vec<BugRow> {
        vec![
            row(A, None, "2026-01-01T00:00:00Z"),
            row(B, Some(A), "2026-01-02T00:00:00Z"),
            row(C, Some(B), "2026-01-03T00:00:00Z"),
        ]
    }

    #[test]
    fn parse_accepts_valid_uuid_case_insensitively() {
        let lower = "0123abcd-0123-4abc-8abc-0123456789ab";
        assert_eq!(parse_bug_ref(lower), Some(lower.to_owned()));
        assert_eq!(
            parse_bug_ref(&lower.to_ascii_uppercase()),
            Some(lower.to_ascii_uppercase())
        );
        assert_eq!(
            parse_bug_ref(&format!("  {lower} ")),
            Some(lower.to_owned())
        );
    }

    #[test]
    fn parse_rejects_malformed_refs() {
        for bad in [
            "",
            "   ",
            "0123abcd-0123-4abc-8abc-0123456789ab0",
            "0123abcd01234abc8abc0123456789ab",
            "0123abcd-0123-4abc8abc-0123456789ab",
            "0123abcg-0123-4abc-8abc-0123456789ab",
            "not-a-bug-id",
        ] {
            assert_eq!(parse_bug_ref(bad), None, "expected None for {bad:?}");
        }
    }

    #[test]
    fn cycle_detection_passes_normal_chain_and_dangling_ref() {
        let rows = chain();
        assert!(!detect_recurrence_cycle(&rows, D, A));
        assert!(!detect_recurrence_cycle(&rows, D, "dangling-id"));
    }

    #[test]
    fn cycle_detection_rejects_self_edge_and_created_cycle() {
        assert!(detect_recurrence_cycle(&chain(), D, D));
        assert!(detect_recurrence_cycle(&chain(), A, C));
    }

    #[test]
    fn cycle_detection_fails_closed_beyond_depth_cap() {
        let rows: Vec<BugRow> = (0..300u32)
            .map(|i| {
                let parent = i.checked_sub(1).map(tail_id);
                owned_row(&tail_id(i), parent.as_deref())
            })
            .collect();
        let chain_tail = tail_id(299);
        assert!(detect_recurrence_cycle(&rows, "tail-new-bug", &chain_tail));
    }

    #[test]
    fn long_chain_within_depth_limit_is_not_a_cycle() {
        let rows: Vec<BugRow> = (0..200u32)
            .map(|i| {
                let parent = i.checked_sub(1).map(tail_id);
                owned_row(&tail_id(i), parent.as_deref())
            })
            .collect();
        let chain_tail = tail_id(199);
        assert!(!detect_recurrence_cycle(&rows, "new-bug", &chain_tail));
    }

    #[test]
    fn chain_context_places_current_between_root_and_descendants() {
        let rows = chain();
        let ctx = build_bug_chain_context(&rows, B).expect("mid-chain bug");
        assert_eq!(ctx.length, 3);
        assert_eq!(ctx.current_index, 1);
        assert_eq!(ctx.root_bug_id, A);
        let ids: Vec<&str> = ctx.entries.iter().map(|r| r.id.as_str()).collect();
        assert_eq!(ids, vec![A, B, C]);

        assert_eq!(build_bug_chain_context(&rows, A).unwrap().current_index, 0);
        assert_eq!(build_bug_chain_context(&rows, C).unwrap().current_index, 2);
    }

    #[test]
    fn chain_context_keeps_closed_predecessor_in_chain() {
        let mut rows = chain();
        rows[0] = row_with_status(A, None, "2026-01-01T00:00:00Z", BugStatus::Closed);
        let ctx = build_bug_chain_context(&rows, B).expect("chain with closed root");
        assert_eq!(ctx.entries[0].bug_status, BugStatus::Closed);
        assert_eq!(ctx.length, 3);
    }

    #[test]
    fn chain_context_rejects_isolated_and_unknown_bugs() {
        let mut rows = chain();
        rows.push(row(D, None, "2026-01-04T00:00:00Z"));
        assert!(build_bug_chain_context(&rows, D).is_none());
        assert!(build_bug_chain_context(&rows, "missing-bug").is_none());
    }

    #[test]
    fn chain_context_orders_entries_by_created_time_not_insertion_order() {
        let rows = vec![
            row(C, Some(A), "2026-01-02T00:00:00Z"),
            row(A, None, "2026-01-01T00:00:00Z"),
        ];
        let ctx = build_bug_chain_context(&rows, A).expect("chain of two");
        let ids: Vec<&str> = ctx.entries.iter().map(|r| r.id.as_str()).collect();
        assert_eq!(ids, vec![A, C]);
    }

    #[test]
    fn chain_context_breaks_time_ties_by_id() {
        let tie_time = "2026-01-02T00:00:00Z";
        let rows = vec![
            row(C, Some(A), tie_time),
            row(B, Some(A), tie_time),
            row(A, None, "2026-01-01T00:00:00Z"),
        ];
        let ctx = build_bug_chain_context(&rows, A).expect("branched root");
        let ids: Vec<&str> = ctx.entries.iter().map(|r| r.id.as_str()).collect();
        assert_eq!(ids, vec![A, B, C]);
    }

    #[test]
    fn full_edge_count_walks_to_root() {
        let rows = chain();
        assert_eq!(full_edge_count(&rows, A), 0);
        assert_eq!(full_edge_count(&rows, B), 1);
        assert_eq!(full_edge_count(&rows, C), 2);
        assert_eq!(full_edge_count(&rows, D), 0);
    }
}
