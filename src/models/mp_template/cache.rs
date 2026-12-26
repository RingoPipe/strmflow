use parking_lot::Mutex;
use regex::Regex;
use std::collections::{HashMap, VecDeque};
use std::sync::{Arc, OnceLock};

pub(super) const MAX_TEMPLATE_LEN: usize = 1024;
pub(super) const MAX_COMPILED_REGEX_BYTES: usize = 256 * 1024;
pub(super) const TEMPLATE_REGEX_CACHE_CAP: usize = 64;

pub(super) enum CacheLookup {
    Hit(Option<Arc<Regex>>),
    Miss,
}

pub(super) struct TemplateRegexCache {
    pub(super) entries: HashMap<String, Option<Arc<Regex>>>,
    pub(super) order: VecDeque<String>,
    cap: usize,
}

impl TemplateRegexCache {
    pub(super) fn new(cap: usize) -> Self {
        Self {
            entries: HashMap::with_capacity(cap),
            order: VecDeque::with_capacity(cap),
            cap,
        }
    }

    pub(super) fn get(&mut self, key: &str) -> CacheLookup {
        let Some(value) = self.entries.get(key).cloned() else {
            return CacheLookup::Miss;
        };
        self.touch(key);
        CacheLookup::Hit(value)
    }

    pub(super) fn insert(&mut self, key: String, value: Option<Arc<Regex>>) -> Option<Arc<Regex>> {
        if self.cap == 0 {
            return value;
        }
        if let Some(existing) = self.entries.get(&key).cloned() {
            self.touch(&key);
            return existing;
        }
        while self.entries.len() >= self.cap {
            if let Some(evicted) = self.order.pop_front() {
                self.entries.remove(&evicted);
            } else {
                break;
            }
        }
        self.order.push_back(key.clone());
        self.entries.insert(key, value.clone());
        value
    }

    fn touch(&mut self, key: &str) {
        if let Some(pos) = self.order.iter().position(|k| k == key) {
            if let Some(existing) = self.order.remove(pos) {
                self.order.push_back(existing);
            }
        }
    }
}

pub(super) fn template_regex_cache() -> &'static Mutex<TemplateRegexCache> {
    static CACHE: OnceLock<Mutex<TemplateRegexCache>> = OnceLock::new();
    CACHE.get_or_init(|| Mutex::new(TemplateRegexCache::new(TEMPLATE_REGEX_CACHE_CAP)))
}
