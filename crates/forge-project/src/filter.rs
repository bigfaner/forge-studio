use crate::repos::BugRow;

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
pub fn matches_search(search: Option<&str>, keys: &[String]) -> bool {
    let Some(term) = search else {
        return true;
    };
    let needle = term.trim().to_lowercase();
    needle.is_empty() || keys.iter().any(|key| key.to_lowercase().contains(&needle))
}
