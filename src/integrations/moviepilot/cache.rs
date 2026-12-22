use std::sync::Arc;
use std::time::{Duration, Instant};

use super::super::IntegrationDispatcher;
use super::parse::MoviePilotRecognizeFallback;

pub(super) const MOVIEPILOT_RECOGNIZE_CACHE_MAX_ENTRIES: usize = 256;
pub(super) const MOVIEPILOT_RECOGNIZE_CACHE_TTL: Duration = Duration::from_secs(60);
pub(super) const MOVIEPILOT_RECOGNIZE_NEGATIVE_CACHE_TTL: Duration = Duration::from_secs(15);
pub(in crate::integrations) const MAX_CONCURRENT_MOVIEPILOT_RECOGNIZE: usize = 4;

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub(in crate::integrations) struct MoviePilotRecognizeKey {
    pub(super) base_url: String,
    pub(super) query_title: String,
}

#[derive(Debug, Clone)]
pub(in crate::integrations) struct CachedMoviePilotRecognize {
    pub(super) value: Option<MoviePilotRecognizeFallback>,
    pub(super) cached_at: Instant,
    pub(super) ttl: Duration,
}

pub(super) fn get_moviepilot_recognize_lock(
    dispatcher: &IntegrationDispatcher,
    key: &MoviePilotRecognizeKey,
) -> Arc<tokio::sync::Mutex<()>> {
    let mut locks = dispatcher.moviepilot_recognize_locks.lock();
    if locks.len() >= MOVIEPILOT_RECOGNIZE_CACHE_MAX_ENTRIES {
        locks.retain(|_, lock| Arc::strong_count(lock) > 1);
    }
    Arc::clone(
        locks
            .entry(key.clone())
            .or_insert_with(|| Arc::new(tokio::sync::Mutex::new(()))),
    )
}

pub(super) fn read_cached_moviepilot_recognize(
    dispatcher: &IntegrationDispatcher,
    key: &MoviePilotRecognizeKey,
) -> Option<Option<MoviePilotRecognizeFallback>> {
    let guard = dispatcher.moviepilot_recognize_cache.read();
    guard.get(key).and_then(|entry| {
        if entry.cached_at.elapsed() <= entry.ttl {
            Some(entry.value.clone())
        } else {
            None
        }
    })
}

pub(super) fn write_cached_moviepilot_recognize(
    dispatcher: &IntegrationDispatcher,
    key: MoviePilotRecognizeKey,
    value: Option<MoviePilotRecognizeFallback>,
    ttl: Duration,
) {
    let mut guard = dispatcher.moviepilot_recognize_cache.write();
    guard.retain(|_, entry| entry.cached_at.elapsed() <= entry.ttl);
    while !guard.contains_key(&key) && guard.len() >= MOVIEPILOT_RECOGNIZE_CACHE_MAX_ENTRIES {
        let Some(oldest_key) = guard
            .iter()
            .min_by_key(|(_, entry)| entry.cached_at)
            .map(|(k, _)| k.clone())
        else {
            break;
        };
        guard.remove(&oldest_key);
    }
    guard.insert(
        key,
        CachedMoviePilotRecognize {
            value,
            cached_at: Instant::now(),
            ttl,
        },
    );
}
