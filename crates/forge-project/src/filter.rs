use crate::repos::{BugRow, BugStatus};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ListSort {
    Active,
    Created,
}

#[derive(Debug, Clone)]
pub struct BugCard {
    pub row: BugRow,
}

#[derive(Debug, Clone)]
pub struct BugListPage {
    pub cards: Vec<BugCard>,
    pub total: u64,
}

#[must_use]
pub fn bug_search_keys(card: &BugCard) -> Vec<String> {
    let row = &card.row;
    let optional = [
        row.suspected.as_deref(),
        row.error_type.as_deref(),
        row.close_reason.as_deref(),
        row.duplicate_of.as_deref(),
    ];
    let required = [
        row.summary.as_str(),
        row.bug_desc.as_str(),
        row.trigger_desc.as_str(),
        row.expected.as_str(),
        row.actual.as_str(),
        row.bug_status.as_str(),
    ];
    required
        .into_iter()
        .chain(optional.into_iter().flatten())
        .filter(|text| !text.is_empty())
        .map(str::to_owned)
        .collect()
}

#[must_use]
pub fn matches_status(card_status: BugStatus, statuses: &[BugStatus]) -> bool {
    statuses.is_empty() || statuses.contains(&card_status)
}

#[must_use]
pub fn matches_search(search: Option<&str>, keys: &[String]) -> bool {
    let Some(term) = search else {
        return true;
    };
    let needle = term.trim().to_lowercase();
    needle.is_empty() || keys.iter().any(|key| key.to_lowercase().contains(&needle))
}

#[must_use]
pub fn sort_bugs(mut cards: Vec<BugCard>, sort: ListSort) -> Vec<BugCard> {
    match sort {
        ListSort::Created => cards.sort_by(newest_first),
        ListSort::Active => cards.sort_by(|a, b| {
            active_rank(a)
                .cmp(&active_rank(b))
                .then_with(|| newest_first(a, b))
        }),
    }
    cards
}

#[must_use]
pub fn page_window(offset: u64, limit: Option<u64>, total: u64) -> (usize, usize) {
    let start = offset.min(total);
    let remaining = total - start;
    let count = limit.unwrap_or(remaining).min(remaining);
    (page_index(start), page_index(count))
}

fn page_index(v: u64) -> usize {
    // 窗口值恒 ≤ total，而 total 源自 usize 行集长度；仅 32 位目标下存在理论截断面。
    usize::try_from(v).unwrap_or(usize::MAX)
}

#[must_use]
pub fn total_of(filtered_len: usize) -> u64 {
    filtered_len as u64
}

fn active_rank(card: &BugCard) -> u8 {
    u8::from(card.row.bug_status != BugStatus::Open)
}

fn newest_first(a: &BugCard, b: &BugCard) -> std::cmp::Ordering {
    b.row
        .created_at
        .cmp(&a.row.created_at)
        .then_with(|| b.row.id.cmp(&a.row.id))
}
