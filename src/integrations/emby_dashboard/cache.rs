use crate::models::{EmbyLibrarySummary, EmbyPosterItem};
use std::collections::{HashMap, VecDeque};
use std::sync::Arc;
use std::time::{Duration, Instant};

use super::super::IntegrationDispatcher;

const MAX_POSTER_CACHE_ENTRIES: usize = 256;
const MAX_POSTER_CACHE_BYTES: usize = 16 * 1024 * 1024;
const POSTER_CACHE_TTL: Duration = Duration::from_secs(1800);
const DASHBOARD_SNAPSHOT_TTL: Duration = Duration::from_secs(20);
const DASHBOARD_SNAPSHOT_STALE_FALLBACK_TTL: Duration = Duration::from_secs(300);
const MAX_SNAPSHOT_FETCH_LOCKS: usize = 32;
pub(in crate::integrations) const MAX_CONCURRENT_REMOTE_COVER_FETCHES: usize = 6;

pub(super) type DashboardSnapshotValue = (
    Vec<EmbyLibrarySummary>,
    Vec<EmbyPosterItem>,
    HashMap<String, (String, Option<String>)>,
);

#[derive(Default)]
pub(in crate::integrations) struct DashboardSnapshotCache {
    key: String,
    cached_at: Option<Instant>,
    value: Option<DashboardSnapshotValue>,
    fetch_locks: HashMap<String, Arc<tokio::sync::Mutex<()>>>,
    #[cfg(test)]
    fresh_ttl_override: Option<Duration>,
    #[cfg(test)]
    stale_ttl_override: Option<Duration>,
}

impl DashboardSnapshotCache {
    fn fresh_ttl(&self) -> Duration {
        #[cfg(test)]
        if let Some(ttl) = self.fresh_ttl_override {
            return ttl;
        }
        DASHBOARD_SNAPSHOT_TTL
    }

    fn stale_ttl(&self) -> Duration {
        #[cfg(test)]
        if let Some(ttl) = self.stale_ttl_override {
            return ttl;
        }
        DASHBOARD_SNAPSHOT_STALE_FALLBACK_TTL
    }

    pub(in crate::integrations) fn get_fresh(&self, key: &str) -> Option<DashboardSnapshotValue> {
        if self.key != key {
            return None;
        }
        let cached_at = self.cached_at?;
        if cached_at.elapsed() <= self.fresh_ttl() {
            return self.value.clone();
        }
        None
    }

    pub(in crate::integrations) fn get_stale(&self, key: &str) -> Option<DashboardSnapshotValue> {
        if self.key != key {
            return None;
        }
        let cached_at = self.cached_at?;
        if cached_at.elapsed() <= self.stale_ttl() {
            return self.value.clone();
        }
        None
    }

    pub(in crate::integrations) fn get_fetch_lock(
        &mut self,
        key: &str,
    ) -> Arc<tokio::sync::Mutex<()>> {
        if self.fetch_locks.len() >= MAX_SNAPSHOT_FETCH_LOCKS {
            self.fetch_locks
                .retain(|_, lock| Arc::strong_count(lock) > 1);
        }
        Arc::clone(
            self.fetch_locks
                .entry(key.to_string())
                .or_insert_with(|| Arc::new(tokio::sync::Mutex::new(()))),
        )
    }

    pub(in crate::integrations) fn put(&mut self, key: String, value: DashboardSnapshotValue) {
        self.key = key;
        self.cached_at = Some(Instant::now());
        self.value = Some(value);
    }

    pub(in crate::integrations) fn clear(&mut self) {
        self.key.clear();
        self.cached_at = None;
        self.value = None;
        self.fetch_locks
            .retain(|_, lock| Arc::strong_count(lock) > 1);
    }

    #[cfg(test)]
    pub(in crate::integrations) fn set_ttls_for_test(
        &mut self,
        fresh_ttl: Duration,
        stale_ttl: Duration,
    ) {
        self.fresh_ttl_override = Some(fresh_ttl);
        self.stale_ttl_override = Some(stale_ttl);
    }

    #[cfg(test)]
    pub(in crate::integrations) fn rewind_cached_at_for_test(&mut self, elapsed: Duration) {
        self.cached_at = Instant::now().checked_sub(elapsed);
    }
}

struct CachedPosterEntry {
    bytes: Vec<u8>,
    content_type: &'static str,
    cached_at: Instant,
}

#[derive(Default)]
pub(in crate::integrations) struct EmbyPosterCache {
    entries: HashMap<String, CachedPosterEntry>,
    order: VecDeque<String>,
    total_bytes: usize,
}

impl EmbyPosterCache {
    pub(in crate::integrations) fn clear(&mut self) {
        self.entries.clear();
        self.order.clear();
        self.total_bytes = 0;
    }

    pub(in crate::integrations) fn get_fresh(
        &mut self,
        key: &str,
    ) -> Option<(Vec<u8>, &'static str)> {
        let is_expired = self
            .entries
            .get(key)
            .map(|e| e.cached_at.elapsed() > POSTER_CACHE_TTL)
            .unwrap_or(false);
        if is_expired {
            self.remove_key(key);
            return None;
        }
        let entry = self.entries.get(key)?;
        let res = (entry.bytes.clone(), entry.content_type);
        if let Some(pos) = self.order.iter().position(|k| k == key) {
            self.order.remove(pos);
            self.order.push_back(key.to_string());
        }
        Some(res)
    }

    pub(in crate::integrations) fn insert(
        &mut self,
        key: String,
        bytes: Vec<u8>,
        content_type: &'static str,
    ) {
        if bytes.len() > MAX_POSTER_CACHE_BYTES / 2 {
            return;
        }
        self.remove_key(&key);
        let new_len = bytes.len();
        self.entries.insert(
            key.clone(),
            CachedPosterEntry {
                bytes,
                content_type,
                cached_at: Instant::now(),
            },
        );
        self.order.push_back(key);
        self.total_bytes = self.total_bytes.saturating_add(new_len);

        while self.entries.len() > MAX_POSTER_CACHE_ENTRIES
            || self.total_bytes > MAX_POSTER_CACHE_BYTES
        {
            let Some(oldest) = self.order.pop_front() else {
                break;
            };
            if let Some(removed) = self.entries.remove(&oldest) {
                self.total_bytes = self.total_bytes.saturating_sub(removed.bytes.len());
            }
        }
    }

    fn remove_key(&mut self, key: &str) {
        if let Some(removed) = self.entries.remove(key) {
            self.total_bytes = self.total_bytes.saturating_sub(removed.bytes.len());
            if let Some(pos) = self.order.iter().position(|k| k == key) {
                self.order.remove(pos);
            }
        }
    }
}

pub(in crate::integrations) fn get_poster_fetch_lock(
    dispatcher: &IntegrationDispatcher,
    cache_key: &str,
) -> Arc<tokio::sync::Mutex<()>> {
    let mut locks = dispatcher.poster_fetch_locks.lock();
    if locks.len() >= MAX_POSTER_CACHE_ENTRIES {
        locks.retain(|_, lock| Arc::strong_count(lock) > 1);
    }
    Arc::clone(
        locks
            .entry(cache_key.to_string())
            .or_insert_with(|| Arc::new(tokio::sync::Mutex::new(()))),
    )
}
