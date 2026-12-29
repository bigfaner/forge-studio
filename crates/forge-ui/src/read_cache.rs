//! 页面读模型缓存（spec G5 缓存与失效）：页面实体持 `PageCache` 缓存读模型结果，
//! 按 `ReadKind` 容量 LRU 驱逐；写径成功后按 (kind, key) 精确失效再重读。
//! 重读完全事件驱动——失效标记 + 既有 invalidate 链的 notify 触发下次访问恰一次读，
//! 无定时器、无轮询、无每帧整块重读；同 key 300 ms 窗口内或在途的失效合并为一次重读。

use std::collections::{HashMap, VecDeque};
use std::sync::Arc;

use chrono::{DateTime, Utc};
use forge_infra::ports::Clock;
use gpui_kit::BorrowAppContext as _;

/// 缓存实体 kind：容量上限逐 kind 固定（SpecDetailCard ≤ 16、BugCard ≤ 64）。
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum ReadKind {
    SpecDetailCard,
    BugCard,
    ShellStatus,
}

impl ReadKind {
    #[must_use]
    pub fn capacity(self) -> usize {
        match self {
            Self::SpecDetailCard => 16,
            Self::BugCard | Self::ShellStatus => 64,
        }
    }
}

/// 同 key 重读合并窗口：窗口内或在途的失效不另起重读。
pub const MERGE_WINDOW_MS: i64 = 300;

pub enum Lookup<V> {
    Hit(Arc<V>),
    InFlight,
    Miss,
}

impl<V> std::fmt::Debug for Lookup<V> {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Hit(_) => f.write_str("Hit"),
            Self::InFlight => f.write_str("InFlight"),
            Self::Miss => f.write_str("Miss"),
        }
    }
}

pub enum Invalidation {
    /// 需发起恰一次重读。
    Scheduled,
    /// 在途或窗口内失效：并入既已排定 / 即将发生的恰一次重读，不再另起。
    Merged,
}

impl std::fmt::Debug for Invalidation {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Scheduled => f.write_str("Scheduled"),
            Self::Merged => f.write_str("Merged"),
        }
    }
}

enum Slot<V> {
    Fresh {
        value: Arc<V>,
        loaded_at: DateTime<Utc>,
    },
    /// 失效后保留旧值：精确重读完成时按旧值做增量校正。
    Stale(Arc<V>),
    Loading,
}

pub struct PageCache<K, V> {
    kind: ReadKind,
    clock: Arc<dyn Clock>,
    slots: HashMap<K, Slot<V>>,
    recency: VecDeque<K>,
}

impl<K, V> std::fmt::Debug for PageCache<K, V> {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        let fresh = self
            .slots
            .values()
            .filter(|slot| matches!(slot, Slot::Fresh { .. }))
            .count();
        f.debug_struct("PageCache")
            .field("kind", &self.kind)
            .field("fresh", &fresh)
            .field("slots", &self.slots.len())
            .finish_non_exhaustive()
    }
}

impl<K: Eq + std::hash::Hash + Clone, V: Send + Sync + 'static> PageCache<K, V> {
    #[must_use]
    pub fn new(kind: ReadKind, clock: Arc<dyn Clock>) -> Self {
        Self {
            kind,
            clock,
            slots: HashMap::new(),
            recency: VecDeque::new(),
        }
    }

    #[must_use]
    pub fn kind(&self) -> ReadKind {
        self.kind
    }

    pub fn lookup(&mut self, key: &K) -> Lookup<V> {
        match self.slots.get(key) {
            Some(Slot::Fresh { value, .. }) => {
                let value = Arc::clone(value);
                self.touch(key);
                Lookup::Hit(value)
            }
            Some(Slot::Loading) => Lookup::InFlight,
            Some(Slot::Stale(_)) | None => Lookup::Miss,
        }
    }

    /// 重读发起：返回被替换槽位的旧值（若有），供调用方做增量校正。
    pub fn begin(&mut self, key: &K) -> Option<Arc<V>> {
        let previous = match self.slots.insert(key.clone(), Slot::Loading) {
            Some(Slot::Fresh { value, .. } | Slot::Stale(value)) => Some(value),
            Some(Slot::Loading) | None => None,
        };
        self.touch(key);
        previous
    }

    pub fn finish(&mut self, key: &K, value: V) {
        self.slots.insert(
            key.clone(),
            Slot::Fresh {
                value: Arc::new(value),
                loaded_at: self.clock.now(),
            },
        );
        self.touch(key);
        self.evict();
    }

    pub fn invalidate(&mut self, key: &K) -> Invalidation {
        enum Prior<V> {
            Fresh(Arc<V>, DateTime<Utc>),
            Stale,
            Loading,
            Absent,
        }
        let prior = match self.slots.get(key) {
            Some(Slot::Fresh { value, loaded_at }) => Prior::Fresh(Arc::clone(value), *loaded_at),
            Some(Slot::Stale(_)) => Prior::Stale,
            Some(Slot::Loading) => Prior::Loading,
            None => Prior::Absent,
        };
        match prior {
            Prior::Loading | Prior::Stale => Invalidation::Merged,
            Prior::Fresh(value, loaded_at) => {
                let merged = (self.clock.now() - loaded_at).num_milliseconds() < MERGE_WINDOW_MS;
                self.slots.insert(key.clone(), Slot::Stale(value));
                if merged {
                    Invalidation::Merged
                } else {
                    Invalidation::Scheduled
                }
            }
            Prior::Absent => Invalidation::Scheduled,
        }
    }

    fn touch(&mut self, key: &K) {
        self.recency.retain(|entry| entry != key);
        self.recency.push_back(key.clone());
    }

    fn fresh_count(&self) -> usize {
        self.slots
            .values()
            .filter(|slot| matches!(slot, Slot::Fresh { .. }))
            .count()
    }

    fn evict(&mut self) {
        while self.fresh_count() > self.kind.capacity() {
            let victim = self
                .recency
                .iter()
                .find(|entry| matches!(self.slots.get(*entry), Some(Slot::Fresh { .. })))
                .cloned();
            let Some(victim) = victim else {
                break;
            };
            self.slots.remove(&victim);
            self.recency.retain(|entry| entry != &victim);
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SpecDetailSnapshot {
    pub card: forge_dispatch::studio_read::SpecDetailCard,
    pub bug_predecessors: HashMap<String, crate::common::bug_read::BugPredecessor>,
    pub doc_rows: Vec<crate::studio_read::DocTreeRow>,
    pub doc_error: Option<String>,
}

#[derive(Clone, Debug)]
pub struct MilestoneSnapshot {
    pub bundle: crate::pages::project::milestone_data::MilestoneBundle,
    pub bug_predecessors: HashMap<String, crate::common::bug_read::BugPredecessor>,
}

#[derive(Debug, Default)]
pub struct NodeSnapshotCache {
    specs: HashMap<(String, String), SpecDetailSnapshot>,
    spec_order: VecDeque<(String, String)>,
    roadmaps: HashMap<(String, String), crate::pages::project::xray_data::XrayGraph>,
    roadmap_order: VecDeque<(String, String)>,
    roadmap_options: HashMap<String, Vec<(String, String)>>,
    milestones: HashMap<(String, String), MilestoneSnapshot>,
    milestone_order: VecDeque<(String, String)>,
}

impl gpui_kit::Global for NodeSnapshotCache {}

const MAX_SPEC_SNAPSHOTS: usize = 32;
const MAX_ROADMAP_SNAPSHOTS: usize = 16;
const MAX_MILESTONE_SNAPSHOTS: usize = 32;

fn put_bounded<K: Eq + std::hash::Hash + Clone, V>(
    map: &mut HashMap<K, V>,
    order: &mut VecDeque<K>,
    limit: usize,
    key: K,
    value: V,
) {
    order.retain(|existing| existing != &key);
    order.push_back(key.clone());
    map.insert(key, value);
    while map.len() > limit {
        let Some(victim) = order.pop_front() else {
            break;
        };
        map.remove(&victim);
    }
}

impl NodeSnapshotCache {
    #[must_use]
    pub fn get_spec(
        cx: &gpui_kit::App,
        project_key: &str,
        slug: &str,
    ) -> Option<SpecDetailSnapshot> {
        cx.try_global::<Self>()?
            .specs
            .get(&(project_key.to_owned(), slug.to_owned()))
            .cloned()
    }

    pub fn put_spec(
        cx: &mut gpui_kit::App,
        project_key: &str,
        slug: &str,
        snapshot: SpecDetailSnapshot,
    ) {
        if !cx.has_global::<Self>() {
            return;
        }
        cx.update_global::<Self, _>(|cache, _| {
            put_bounded(
                &mut cache.specs,
                &mut cache.spec_order,
                MAX_SPEC_SNAPSHOTS,
                (project_key.to_owned(), slug.to_owned()),
                snapshot,
            );
        });
    }

    #[must_use]
    pub fn get_roadmap(
        cx: &gpui_kit::App,
        project_key: &str,
        slug: &str,
    ) -> Option<crate::pages::project::xray_data::XrayGraph> {
        cx.try_global::<Self>()?
            .roadmaps
            .get(&(project_key.to_owned(), slug.to_owned()))
            .cloned()
    }

    pub fn put_roadmap(
        cx: &mut gpui_kit::App,
        project_key: &str,
        slug: &str,
        graph: crate::pages::project::xray_data::XrayGraph,
    ) {
        if !cx.has_global::<Self>() {
            return;
        }
        cx.update_global::<Self, _>(|cache, _| {
            put_bounded(
                &mut cache.roadmaps,
                &mut cache.roadmap_order,
                MAX_ROADMAP_SNAPSHOTS,
                (project_key.to_owned(), slug.to_owned()),
                graph,
            );
        });
    }

    #[must_use]
    pub fn get_roadmap_options(
        cx: &gpui_kit::App,
        project_key: &str,
    ) -> Option<Vec<(String, String)>> {
        cx.try_global::<Self>()?
            .roadmap_options
            .get(project_key)
            .cloned()
    }

    pub fn put_roadmap_options(
        cx: &mut gpui_kit::App,
        project_key: &str,
        options: Vec<(String, String)>,
    ) {
        if !cx.has_global::<Self>() {
            return;
        }
        cx.update_global::<Self, _>(|cache, _| {
            cache
                .roadmap_options
                .insert(project_key.to_owned(), options);
        });
    }

    #[must_use]
    pub fn get_milestone(
        cx: &gpui_kit::App,
        project_key: &str,
        milestone_id: &str,
    ) -> Option<MilestoneSnapshot> {
        cx.try_global::<Self>()?
            .milestones
            .get(&(project_key.to_owned(), milestone_id.to_owned()))
            .cloned()
    }

    pub fn put_milestone(
        cx: &mut gpui_kit::App,
        project_key: &str,
        milestone_id: &str,
        snapshot: MilestoneSnapshot,
    ) {
        if !cx.has_global::<Self>() {
            return;
        }
        cx.update_global::<Self, _>(|cache, _| {
            put_bounded(
                &mut cache.milestones,
                &mut cache.milestone_order,
                MAX_MILESTONE_SNAPSHOTS,
                (project_key.to_owned(), milestone_id.to_owned()),
                snapshot,
            );
        });
    }

    pub fn invalidate_spec(cx: &mut gpui_kit::App, slug: &str) {
        if !cx.has_global::<Self>() {
            return;
        }
        cx.update_global::<Self, _>(|cache, _| {
            cache.specs.retain(|(_, key_slug), _| key_slug != slug);
            cache.spec_order.retain(|(_, key_slug)| key_slug != slug);
            cache.roadmaps.clear();
            cache.roadmap_order.clear();
            cache.milestones.clear();
            cache.milestone_order.clear();
        });
    }

    pub fn invalidate_all(cx: &mut gpui_kit::App) {
        if !cx.has_global::<Self>() {
            return;
        }
        cx.update_global::<Self, _>(|cache, _| {
            cache.specs.clear();
            cache.spec_order.clear();
            cache.roadmaps.clear();
            cache.roadmap_order.clear();
            cache.roadmap_options.clear();
            cache.milestones.clear();
            cache.milestone_order.clear();
        });
    }
}

#[cfg(test)]
mod tests {
    use std::sync::atomic::{AtomicI64, Ordering};

    use chrono::TimeDelta;

    use super::*;

    struct ShiftClock(Arc<AtomicI64>);

    impl Clock for ShiftClock {
        fn now(&self) -> DateTime<Utc> {
            Utc::now() + TimeDelta::milliseconds(self.0.load(Ordering::SeqCst))
        }
    }

    fn cache() -> PageCache<String, u64> {
        PageCache::new(
            ReadKind::SpecDetailCard,
            Arc::new(ShiftClock(Arc::new(AtomicI64::new(0)))),
        )
    }

    #[test]
    fn hit_and_inflight_lookup_without_reread() {
        let mut cache = cache();
        assert!(matches!(cache.lookup(&"a".to_owned()), Lookup::Miss));
        cache.begin(&"a".to_owned());
        assert!(matches!(cache.lookup(&"a".to_owned()), Lookup::InFlight));
        cache.finish(&"a".to_owned(), 1);
        assert!(matches!(cache.lookup(&"a".to_owned()), Lookup::Hit(_)));
    }

    #[test]
    fn invalidation_within_window_merges_to_one_scheduled_reread() {
        let mut cache = cache();
        cache.begin(&"a".to_owned());
        cache.finish(&"a".to_owned(), 1);
        assert!(matches!(
            cache.invalidate(&"a".to_owned()),
            Invalidation::Merged
        ));
        assert!(matches!(
            cache.invalidate(&"a".to_owned()),
            Invalidation::Merged
        ));
        assert!(matches!(cache.lookup(&"a".to_owned()), Lookup::Miss));
        cache.begin(&"a".to_owned());
        assert_eq!(
            cache.begin(&"a".to_owned()),
            None,
            "第二次失效并入了在途的那一次重读"
        );
        cache.finish(&"a".to_owned(), 2);
        assert!(matches!(cache.lookup(&"a".to_owned()), Lookup::Hit(_)));
    }

    #[test]
    fn invalidation_beyond_window_schedules_a_reread() {
        let mut cache = cache();
        cache.begin(&"a".to_owned());
        cache.finish(&"a".to_owned(), 1);
        cache.begin(&"a".to_owned());
        cache.finish(&"a".to_owned(), 2);
        cache.invalidate(&"a".to_owned());
        assert!(
            matches!(cache.invalidate(&"a".to_owned()), Invalidation::Merged),
            "同 key 已失效的重复失效并入同一次重读"
        );
        assert!(matches!(cache.lookup(&"a".to_owned()), Lookup::Miss));
    }

    #[test]
    fn begin_returns_displaced_stale_value_for_delta_correction() {
        let mut cache = cache();
        cache.begin(&"a".to_owned());
        cache.finish(&"a".to_owned(), 7);
        cache.invalidate(&"a".to_owned());
        assert_eq!(cache.begin(&"a".to_owned()).map(|v| *v), Some(7));
    }

    #[test]
    fn lru_evicts_least_recently_used_fresh_entry() {
        let mut cache = cache();
        let keys: Vec<String> = (0..17).map(|i| format!("spec-{i}")).collect();
        for (i, key) in keys.iter().enumerate() {
            cache.begin(key);
            cache.finish(key, i as u64);
        }
        for key in keys.iter().skip(1) {
            assert!(matches!(cache.lookup(key), Lookup::Hit(_)));
        }
        assert!(
            matches!(cache.lookup(&keys[0]), Lookup::Miss),
            "容量 16，第 17 个入册驱逐最久未用"
        );
        assert_eq!(cache.fresh_count(), 16);
        cache.begin(&keys[0]);
        cache.finish(&keys[0], 0);
        assert_eq!(cache.fresh_count(), 16);
    }
}
