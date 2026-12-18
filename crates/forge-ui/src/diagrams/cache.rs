use std::collections::{HashMap, VecDeque};
use std::sync::{Mutex, OnceLock};

const CAPACITY: usize = 64;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct CacheKey {
    pub source_hash: u64,
    pub lib_version: &'static str,
    pub theme_hash: u64,
}

#[derive(Debug, Default)]
pub struct LruCache {
    map: HashMap<CacheKey, String>,
    order: VecDeque<CacheKey>,
}

impl LruCache {
    pub fn get(&mut self, key: &CacheKey) -> Option<&str> {
        if !self.map.contains_key(key) {
            return None;
        }
        self.touch(key);
        self.map.get(key).map(String::as_str)
    }

    pub fn put(&mut self, key: CacheKey, svg: String) {
        let replaced = self.map.insert(key, svg).is_some();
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

pub fn get(key: &CacheKey) -> Option<String> {
    let mut guard = cache().lock().ok()?;
    guard.get(key).map(str::to_owned)
}

pub fn put(key: CacheKey, svg: String) {
    if let Ok(mut guard) = cache().lock() {
        guard.put(key, svg);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn key(n: u64) -> CacheKey {
        CacheKey {
            source_hash: n,
            lib_version: "test",
            theme_hash: 0,
        }
    }

    #[test]
    fn evicts_least_recently_used_beyond_capacity() {
        let mut cache = LruCache::default();
        for n in 0..CAPACITY as u64 {
            cache.put(key(n), format!("svg-{n}"));
        }
        assert_eq!(cache.get(&key(0)), Some("svg-0"));
        cache.put(key(CAPACITY as u64), "svg-new".to_owned());
        assert_eq!(cache.get(&key(1)), None);
        assert_eq!(cache.get(&key(0)), Some("svg-0"));
        assert_eq!(cache.get(&key(CAPACITY as u64)), Some("svg-new"));
    }

    #[test]
    fn miss_on_changed_source_or_version_or_theme() {
        let mut cache = LruCache::default();
        cache.put(key(1), "svg".to_owned());
        assert_eq!(cache.get(&key(1)), Some("svg"));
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
}
