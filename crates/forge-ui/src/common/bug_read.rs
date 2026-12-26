//! Bug 详情读缝缓存：同 bug 点开不重拉（读面装配正本，ledger / overview / spec_detail 共用）。
use std::collections::{HashMap, HashSet};
use std::sync::Arc;

use chrono::{DateTime, Utc};
use forge_dispatch::studio_read::{
    BugIdInput, GetBugResponse, ReadError, TaskDetailCard, TaskDetailCardInput,
};
use forge_infra::ports::Clock;

use crate::read_cache::{Lookup, PageCache, ReadKind};

pub trait BugDetailReader {
    fn bug_detail(&self, input: &BugIdInput) -> Result<GetBugResponse, ReadError>;
}

pub trait TaskDetailReader {
    fn task_detail_card(&self, input: &TaskDetailCardInput) -> Result<TaskDetailCard, ReadError>;
}

pub type ReadDiagSink = Arc<dyn Fn(&str) + Send + Sync>;

pub(crate) fn report_degraded(
    sink: &ReadDiagSink,
    face: &str,
    project_key: &str,
    code: &str,
    detail: &str,
) {
    sink(&format!(
        "studio-read degraded: face={face} project={project_key} code={code} detail={detail}\n"
    ));
}

pub type BugDetailCache = PageCache<String, GetBugResponse>;

#[must_use]
pub fn new_detail_cache() -> BugDetailCache {
    PageCache::new(ReadKind::BugCard, Arc::new(WallClock))
}

pub fn open_bug(
    cache: &mut BugDetailCache,
    reader: &dyn BugDetailReader,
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

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct BugPredecessor {
    pub id: String,
    pub status: String,
    pub branch: Option<String>,
    pub summary: String,
}

#[must_use]
pub fn load_predecessors(
    reader: &dyn BugDetailReader,
    ids: impl IntoIterator<Item = String>,
) -> HashMap<String, BugPredecessor> {
    let unique: HashSet<String> = ids.into_iter().filter(|id| !id.trim().is_empty()).collect();
    let mut out = HashMap::with_capacity(unique.len());
    for id in unique {
        if let Ok(resp) = reader.bug_detail(&BugIdInput { bug_id: id.clone() }) {
            let row = resp.card.row;
            out.insert(
                id,
                BugPredecessor {
                    id: row.id,
                    status: row.bug_status.as_str().to_owned(),
                    branch: row.branch,
                    summary: row.summary,
                },
            );
        }
    }
    out
}

struct WallClock;

impl Clock for WallClock {
    fn now(&self) -> DateTime<Utc> {
        Utc::now()
    }
}
