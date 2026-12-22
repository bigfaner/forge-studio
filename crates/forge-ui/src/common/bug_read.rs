//! Bug 详情读缝缓存：同 bug 点开不重拉（读面装配正本，ledger / overview / spec_detail 共用）。
use std::sync::Arc;

use chrono::{DateTime, Utc};
use forge_dispatch::studio_read::{BugIdInput, GetBugResponse, ReadError};
use forge_infra::ports::Clock;

use crate::read_cache::{Lookup, PageCache, ReadKind};
use crate::studio_read::SharedReader;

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
