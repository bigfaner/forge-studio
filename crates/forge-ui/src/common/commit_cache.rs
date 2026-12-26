use std::collections::{HashMap, HashSet};
use std::sync::Arc;

use forge_project::{CommitReadError, CommitSummary};
use gpui_kit::{App, AppContext, Global};

pub trait CommitSummaryLoader: Send + Sync {
    fn load_summaries(
        &self,
        project_key: &str,
        hashes: &[String],
    ) -> Result<Vec<CommitSummary>, CommitReadError>;
}

#[derive(Debug, Clone)]
enum CacheEntry {
    Pending,
    Ready(CommitSummary),
    Failed,
}

pub struct CommitMetaCache {
    entries: HashMap<(String, String), CacheEntry>,
    loader: Arc<dyn CommitSummaryLoader>,
}

impl Global for CommitMetaCache {}

impl std::fmt::Debug for CommitMetaCache {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("CommitMetaCache")
            .field("entry_count", &self.entries.len())
            .finish_non_exhaustive()
    }
}

impl CommitMetaCache {
    #[must_use]
    pub fn new(loader: Arc<dyn CommitSummaryLoader>) -> Self {
        Self {
            entries: HashMap::new(),
            loader,
        }
    }

    #[must_use]
    pub fn get(&self, project_key: &str, hash: &str) -> Option<&CommitSummary> {
        let normalized = normalize_hash(hash);
        if normalized.is_empty() {
            return None;
        }
        match self.entries.get(&(project_key.to_owned(), normalized)) {
            Some(CacheEntry::Ready(summary)) => Some(summary),
            _ => None,
        }
    }

    #[must_use]
    pub fn get_in<'a>(cx: &'a App, project_key: &str, hash: &str) -> Option<&'a CommitSummary> {
        cx.try_global::<Self>()
            .and_then(|cache| cache.get(project_key, hash))
    }

    pub fn plan_prewarm(
        &mut self,
        project_key: &str,
        hashes: impl IntoIterator<Item = String>,
    ) -> Vec<String> {
        let mut seen = HashSet::new();
        let mut to_fetch = Vec::new();
        for raw in hashes {
            let normalized = normalize_hash(&raw);
            if normalized.is_empty() || !seen.insert(normalized.clone()) {
                continue;
            }
            let key = (project_key.to_owned(), normalized.clone());
            if self.entries.contains_key(&key) {
                continue;
            }
            self.entries.insert(key, CacheEntry::Pending);
            to_fetch.push(normalized);
        }
        to_fetch
    }

    pub fn apply_batch(
        &mut self,
        project_key: &str,
        requested: &[String],
        result: Result<Vec<CommitSummary>, CommitReadError>,
    ) {
        match result {
            Ok(summaries) => {
                let mut matched = HashSet::new();
                for summary in summaries {
                    let hash = normalize_hash(&summary.hash);
                    if hash.is_empty() {
                        continue;
                    }
                    matched.insert(hash.clone());
                    self.entries.insert(
                        (project_key.to_owned(), hash.clone()),
                        CacheEntry::Ready(summary.clone()),
                    );
                    self.alias_prefixes(project_key, &hash, &summary, requested, &mut matched);
                }
                for req in requested {
                    let norm_req = normalize_hash(req);
                    if !norm_req.is_empty() && !matched.contains(&norm_req) {
                        self.entries
                            .insert((project_key.to_owned(), norm_req), CacheEntry::Failed);
                    }
                }
            }
            Err(_) => {
                for req in requested {
                    let norm_req = normalize_hash(req);
                    if !norm_req.is_empty() {
                        self.entries
                            .insert((project_key.to_owned(), norm_req), CacheEntry::Failed);
                    }
                }
            }
        }
    }

    fn alias_prefixes(
        &mut self,
        project_key: &str,
        full_hash: &str,
        summary: &CommitSummary,
        requested: &[String],
        matched: &mut HashSet<String>,
    ) {
        for req in requested {
            let norm_req = normalize_hash(req);
            if !norm_req.is_empty() && norm_req != full_hash && full_hash.starts_with(&norm_req) {
                matched.insert(norm_req.clone());
                self.entries.insert(
                    (project_key.to_owned(), norm_req),
                    CacheEntry::Ready(summary.clone()),
                );
            }
        }
    }

    pub fn prewarm(project_key: &str, hashes: impl IntoIterator<Item = String>, cx: &mut App) {
        if !cx.has_global::<Self>() {
            return;
        }
        let cache = cx.global_mut::<Self>();
        let to_fetch = cache.plan_prewarm(project_key, hashes);
        if to_fetch.is_empty() {
            return;
        }
        let loader = Arc::clone(&cache.loader);
        let bg_project = project_key.to_owned();
        let bg_hashes = to_fetch.clone();
        let task =
            cx.background_spawn(async move { loader.load_summaries(&bg_project, &bg_hashes) });
        let fg_project = project_key.to_owned();
        cx.spawn(async move |cx| {
            let outcome = task.await;
            cx.update(|cx| {
                if cx.has_global::<Self>() {
                    cx.global_mut::<Self>()
                        .apply_batch(&fg_project, &to_fetch, outcome);
                }
            });
        })
        .detach();
    }

    pub fn invalidate_project(&mut self, project_key: &str) {
        self.entries.retain(|(proj, _), _| proj != project_key);
    }
}

fn normalize_hash(hash: &str) -> String {
    hash.trim().to_ascii_lowercase()
}

#[cfg(test)]
mod tests {
    use std::sync::Mutex;

    use super::*;

    struct FakeLoader {
        calls: Mutex<Vec<(String, Vec<String>)>>,
        response: Mutex<Result<Vec<CommitSummary>, CommitReadError>>,
    }

    impl FakeLoader {
        fn ok(summaries: Vec<CommitSummary>) -> Self {
            Self {
                calls: Mutex::new(Vec::new()),
                response: Mutex::new(Ok(summaries)),
            }
        }

        fn err(error: CommitReadError) -> Self {
            Self {
                calls: Mutex::new(Vec::new()),
                response: Mutex::new(Err(error)),
            }
        }
    }

    impl CommitSummaryLoader for FakeLoader {
        fn load_summaries(
            &self,
            project_key: &str,
            hashes: &[String],
        ) -> Result<Vec<CommitSummary>, CommitReadError> {
            self.calls
                .lock()
                .expect("lock")
                .push((project_key.to_owned(), hashes.to_vec()));
            self.response.lock().expect("lock").clone()
        }
    }

    fn sample_summary(hash: &str, subject: &str) -> CommitSummary {
        CommitSummary {
            hash: hash.to_owned(),
            author: "Alice".to_owned(),
            time: "2026-01-01T00:00:00Z".to_owned(),
            subject: subject.to_owned(),
            body: "detail line".to_owned(),
        }
    }

    #[test]
    fn plan_prewarm_dedupes_normalizes_and_skips_cached() {
        let loader = Arc::new(FakeLoader::ok(Vec::new()));
        let mut cache = CommitMetaCache::new(loader);

        let first = cache.plan_prewarm(
            "proj-a",
            [
                " ABC1234 ".to_owned(),
                "abc1234".to_owned(),
                String::new(),
                "def5678".to_owned(),
            ],
        );
        assert_eq!(first, vec!["abc1234", "def5678"]);

        let second = cache.plan_prewarm("proj-a", ["abc1234".to_owned(), "999aaaa".to_owned()]);
        assert_eq!(second, vec!["999aaaa"]);
    }

    #[test]
    fn apply_batch_populates_ready_and_marks_unmatched_failed() {
        let hash = "0123456789abcdef0123456789abcdef01234567";
        let loader = Arc::new(FakeLoader::ok(Vec::new()));
        let mut cache = CommitMetaCache::new(loader);

        let requested = cache.plan_prewarm("proj-a", [hash.to_owned(), "deadbeef".to_owned()]);
        cache.apply_batch(
            "proj-a",
            &requested,
            Ok(vec![sample_summary(hash, "feat: ok")]),
        );

        let summary = cache
            .get("proj-a", &hash.to_ascii_uppercase())
            .expect("hit");
        assert_eq!(summary.subject, "feat: ok");
        assert!(cache.get("proj-a", "deadbeef").is_none());
        assert!(cache.get("proj-b", hash).is_none());
        assert_eq!(
            cache.plan_prewarm("proj-a", ["deadbeef".to_owned()]),
            Vec::<String>::new()
        );
    }

    #[test]
    fn apply_batch_error_marks_failed_and_invalidate_clears_project() {
        let loader = Arc::new(FakeLoader::err(CommitReadError::NotGitDir {
            path: "/tmp".to_owned(),
        }));
        let mut cache = CommitMetaCache::new(loader);

        let requested = cache.plan_prewarm("proj-a", ["abc1234".to_owned()]);
        cache.apply_batch(
            "proj-a",
            &requested,
            Err(CommitReadError::NotGitDir {
                path: "/tmp".to_owned(),
            }),
        );
        assert!(cache.get("proj-a", "abc1234").is_none());
        assert_eq!(
            cache.plan_prewarm("proj-a", ["abc1234".to_owned()]),
            Vec::<String>::new()
        );

        cache.invalidate_project("proj-a");
        assert_eq!(
            cache.plan_prewarm("proj-a", ["abc1234".to_owned()]),
            vec!["abc1234"]
        );
    }

    #[gpui_kit::gpui::test]
    fn prewarm_loads_in_background_and_caches_per_project(cx: &mut gpui_kit::TestAppContext) {
        let hash = "0123456789abcdef0123456789abcdef01234567";
        let loader = Arc::new(FakeLoader::ok(vec![sample_summary(hash, "feat: bg")]));
        let loader_ref = Arc::clone(&loader);

        cx.update(|cx| {
            cx.set_global(CommitMetaCache::new(loader_ref));
            assert!(CommitMetaCache::get_in(cx, "proj-a", hash).is_none());
            CommitMetaCache::prewarm("proj-a", [hash.to_owned()], cx);
        });

        cx.run_until_parked();

        cx.update(|cx| {
            let cached = CommitMetaCache::get_in(cx, "proj-a", hash).expect("cached");
            assert_eq!(cached.subject, "feat: bg");
            CommitMetaCache::prewarm("proj-a", [hash.to_owned()], cx);
        });

        cx.run_until_parked();
        assert_eq!(loader.calls.lock().expect("lock").len(), 1);
    }
}
