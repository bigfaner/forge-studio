use std::collections::{HashMap, VecDeque};
use std::sync::{Arc, Mutex, OnceLock};

use gpui_kit::Image;

const CAPACITY: usize = 64;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct CacheKey {
    pub source_hash: u64,
    pub lib_version: &'static str,
    pub theme_hash: u64,
}

#[derive(Debug, Default)]
pub struct LruCache {
    map: HashMap<CacheKey, Arc<Image>>,
    order: VecDeque<CacheKey>,
}

impl LruCache {
    pub fn get(&mut self, key: &CacheKey) -> Option<Arc<Image>> {
        if !self.map.contains_key(key) {
            return None;
        }
        self.touch(key);
        self.map.get(key).cloned()
    }

    pub fn put(&mut self, key: CacheKey, image: Arc<Image>) {
        let replaced = self.map.insert(key, image).is_some();
        if replaced {
            self.touch(&key);
            return;
        }
        if self.order.len() >= CAPACITY
            && let Some(evicted) = self.order.pop_front()
        {
            self.map.remove(&evicted);
        }
        self.order.push_back(key);
    }

    fn touch(&mut self, key: &CacheKey) {
        if let Some(position) = self.order.iter().position(|entry| entry == key) {
            self.order.remove(position);
        }
        self.order.push_back(*key);
    }
}

static CACHE: OnceLock<Mutex<LruCache>> = OnceLock::new();

fn cache() -> &'static Mutex<LruCache> {
    CACHE.get_or_init(|| Mutex::new(LruCache::default()))
}

#[must_use]
pub fn get(key: &CacheKey) -> Option<Arc<Image>> {
    let mut guard = cache().lock().ok()?;
    guard.get(key)
}

pub fn put(key: CacheKey, image: Arc<Image>) {
    if let Ok(mut guard) = cache().lock() {
        guard.put(key, image);
    }
}

#[cfg(test)]
mod tests {
    use gpui_kit::{Image, ImageFormat};

    use super::*;

    fn key(n: u64) -> CacheKey {
        CacheKey {
            source_hash: n,
            lib_version: "test",
            theme_hash: 0,
        }
    }

    fn image(n: u64) -> Arc<Image> {
        Arc::new(Image::from_bytes(
            ImageFormat::Svg,
            format!("<svg>{n}</svg>").into_bytes(),
        ))
    }

    fn assert_same_image(hit: Option<Arc<Image>>, expected: &Arc<Image>) {
        let hit = hit.expect("expected a cache hit");
        assert!(Arc::ptr_eq(&hit, expected));
    }

    #[test]
    fn evicts_least_recently_used_beyond_capacity() {
        let mut cache = LruCache::default();
        for n in 0..CAPACITY as u64 {
            cache.put(key(n), image(n));
        }
        let evicted = image(0);
        cache.put(key(0), Arc::clone(&evicted));
        let newcomer = image(CAPACITY as u64);
        cache.put(key(CAPACITY as u64), Arc::clone(&newcomer));
        assert!(cache.get(&key(1)).is_none());
        assert_same_image(cache.get(&key(0)), &evicted);
        assert_same_image(cache.get(&key(CAPACITY as u64)), &newcomer);
    }

    #[test]
    fn miss_on_changed_source_or_version_or_theme() {
        let mut cache = LruCache::default();
        let cached = image(1);
        cache.put(key(1), Arc::clone(&cached));
        assert_same_image(cache.get(&key(1)), &cached);
        assert!(cache.get(&key(2)).is_none());
        let version_changed = CacheKey {
            lib_version: "other",
            ..key(1)
        };
        let theme_changed = CacheKey {
            theme_hash: 7,
            ..key(1)
        };
        assert!(cache.get(&version_changed).is_none());
        assert!(cache.get(&theme_changed).is_none());
    }

    #[test]
    fn repeated_hits_return_the_same_arc_without_rebuilding_image() {
        let key = key(1);
        let image = image(1);
        let mut cache = LruCache::default();
        cache.put(key, Arc::clone(&image));
        let first = cache.get(&key).expect("first hit");
        let second = cache.get(&key).expect("second hit");
        assert!(Arc::ptr_eq(&first, &second));
        assert!(Arc::ptr_eq(&first, &image));
    }

    #[test]
    fn old_lib_version_entries_miss_after_lib_version_bump() {
        let mut cache = LruCache::default();
        let old_version_key = CacheKey {
            lib_version: "0.2.2+forge.2",
            ..key(1)
        };
        let stale = image(9);
        cache.put(old_version_key, Arc::clone(&stale));
        let current_key = CacheKey {
            lib_version: crate::diagrams::render::DIAGRAMS_LIB_VERSION,
            ..key(1)
        };
        assert!(cache.get(&current_key).is_none());
        assert_same_image(cache.get(&old_version_key), &stale);
    }
}
