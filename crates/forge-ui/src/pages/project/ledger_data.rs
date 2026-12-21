//! 台账读面装配（architecture §2）：本 spec 唯一 import bug 内核读面的文件。
//! 打开台账 = bug_stats 一次 + bug_list 一次；详情只点开时调用并缓存（同 bug 不重拉）。

use std::sync::Arc;

use chrono::{DateTime, Utc};
use forge_dispatch::studio_read::{
    BugIdInput, BugListPage, BugStats, BugStatsInput, GetBugResponse, ListBugsInput, ReadError,
};
use forge_infra::ports::Clock;

use crate::read_cache::{Lookup, PageCache, ReadKind};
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

pub type BugDetailCache = PageCache<String, GetBugResponse>;

#[must_use]
pub fn new_detail_cache() -> BugDetailCache {
    PageCache::new(ReadKind::BugCard, Arc::new(WallClock))
}

pub fn open_bug(
    cache: &mut BugDetailCache,
    reader: &SharedReader,
    bug_id: &str,
) -> Result<Arc<GetBugResponse>, ReadError> {
    let key = bug_id.to_owned();
    if let Lookup::Hit(value) = cache.lookup(&key) {
        return Ok(value);
    }
    let response = reader.bug_detail(&BugIdInput {
        bug_id: bug_id.to_owned(),
    })?;
    let shared = Arc::new(response.clone());
    cache.begin(&key);
    cache.finish(&key, response);
    Ok(shared)
}

struct WallClock;

impl Clock for WallClock {
    fn now(&self) -> DateTime<Utc> {
        Utc::now()
    }
}
