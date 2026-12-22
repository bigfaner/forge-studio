//! 台账读面装配：打开台账 = bug_stats 一次 + bug_list 一次（Bug 详情缓存见 common/bug_read）。
use forge_dispatch::studio_read::{BugListPage, BugStats, BugStatsInput, ListBugsInput, ReadError};

use crate::studio_read::SharedReader;

#[derive(Debug)]
pub struct LedgerSnapshot {
    pub stats: BugStats,
    pub rows: BugListPage,
}

pub fn load_ledger_view(
    reader: &SharedReader,
    stats_input: &BugStatsInput,
    list_input: &ListBugsInput,
) -> Result<LedgerSnapshot, ReadError> {
    let stats = reader.bug_stats(stats_input)?;
    let rows = reader.bug_list(list_input)?;
    Ok(LedgerSnapshot { stats, rows })
}
