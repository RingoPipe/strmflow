use crate::filemanager;
use parking_lot::Mutex;
use std::collections::HashMap;
use std::sync::Arc;
use std::time::{Duration, Instant};

pub const DEFAULT_ARCHIVE_TOKEN_TTL: Duration = Duration::from_secs(1800);
pub const DEFAULT_ARCHIVE_TOKEN_CAPACITY: usize = 256;

struct PendingArchiveToken {
    plan: Arc<filemanager::PreparedArchivePlan>,
    expires_at: Instant,
    seq: u64,
}

struct ArchiveTokenStoreInner {
    entries: HashMap<String, PendingArchiveToken>,
    next_seq: u64,
}

pub struct ArchiveTokenStore {
    ttl: Duration,
    capacity: usize,
    inner: Mutex<ArchiveTokenStoreInner>,
}

impl ArchiveTokenStore {
    pub fn new(ttl: Duration, capacity: usize) -> Self {
        Self {
            ttl,
            capacity: capacity.max(1),
            inner: Mutex::new(ArchiveTokenStoreInner {
                entries: HashMap::new(),
                next_seq: 0,
            }),
        }
    }

    pub fn insert(&self, token: String, plan: Arc<filemanager::PreparedArchivePlan>) {
        self.insert_at(token, plan, Instant::now());
    }

    pub fn get(&self, token: &str) -> Option<Arc<filemanager::PreparedArchivePlan>> {
        self.get_at(token, Instant::now())
    }

    pub fn acquire_for_stream(&self, token: &str) -> Option<Arc<filemanager::PreparedArchivePlan>> {
        self.acquire_for_stream_at(token, Instant::now())
    }

    pub(super) fn insert_at(
        &self,
        token: String,
        plan: Arc<filemanager::PreparedArchivePlan>,
        now: Instant,
    ) {
        let mut inner = self.inner.lock();
        inner.entries.retain(|_, v| v.expires_at > now);
        while !inner.entries.contains_key(&token) && inner.entries.len() >= self.capacity {
            let Some(oldest_key) = inner
                .entries
                .iter()
                .min_by_key(|(_, v)| (v.expires_at, v.seq))
                .map(|(k, _)| k.clone())
            else {
                break;
            };
            inner.entries.remove(&oldest_key);
        }
        let seq = inner.next_seq;
        inner.next_seq = inner.next_seq.wrapping_add(1);
        inner.entries.insert(
            token,
            PendingArchiveToken {
                plan,
                expires_at: now + self.ttl,
                seq,
            },
        );
    }

    pub(super) fn get_at(
        &self,
        token: &str,
        now: Instant,
    ) -> Option<Arc<filemanager::PreparedArchivePlan>> {
        let mut inner = self.inner.lock();
        inner.entries.retain(|_, v| v.expires_at > now);
        inner.entries.get(token).map(|p| Arc::clone(&p.plan))
    }

    pub(super) fn acquire_for_stream_at(
        &self,
        token: &str,
        now: Instant,
    ) -> Option<Arc<filemanager::PreparedArchivePlan>> {
        let mut inner = self.inner.lock();
        inner.entries.retain(|_, v| v.expires_at > now);
        let reusable = inner
            .entries
            .get(token)
            .map(|p| p.plan.format == filemanager::FmArchiveFormat::Tar)?;
        if reusable {
            inner.entries.get(token).map(|p| Arc::clone(&p.plan))
        } else {
            inner.entries.remove(token).map(|p| p.plan)
        }
    }

    #[cfg(test)]
    pub(super) fn len(&self) -> usize {
        self.inner.lock().entries.len()
    }
}
