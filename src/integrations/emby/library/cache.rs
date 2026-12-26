use crate::models::MediaServerType;
use std::sync::Arc;
use std::time::{Duration, Instant};

use super::super::super::IntegrationDispatcher;
use super::matching::match_library_name_for_path;

const EMBY_LIBRARY_FOLDERS_CACHE_MAX_ENTRIES: usize = 64;
const EMBY_LIBRARY_FOLDERS_CACHE_TTL: Duration = Duration::from_secs(60);

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub(in crate::integrations) struct EmbyLibraryFoldersKey {
    pub(in crate::integrations::emby) server_id: String,
    pub(in crate::integrations::emby) server_type: MediaServerType,
    pub(in crate::integrations::emby) base_host: String,
}

#[derive(Debug, Clone)]
pub(in crate::integrations) struct CachedEmbyLibraryFolders {
    pub(in crate::integrations::emby) selectable: Option<Vec<(String, String)>>,
    pub(in crate::integrations::emby) virtual_folders: Option<Vec<(String, String)>>,
    pub(in crate::integrations::emby) cached_at: Instant,
}

pub(super) fn get_emby_library_folders_lock(
    dispatcher: &IntegrationDispatcher,
    key: &EmbyLibraryFoldersKey,
) -> Arc<tokio::sync::Mutex<()>> {
    let mut locks = dispatcher.emby_library_folders_locks.lock();
    if locks.len() >= EMBY_LIBRARY_FOLDERS_CACHE_MAX_ENTRIES {
        locks.retain(|_, lock| Arc::strong_count(lock) > 1);
    }
    Arc::clone(
        locks
            .entry(key.clone())
            .or_insert_with(|| Arc::new(tokio::sync::Mutex::new(()))),
    )
}

pub(super) fn read_cached_emby_library_folders(
    dispatcher: &IntegrationDispatcher,
    key: &EmbyLibraryFoldersKey,
) -> Option<CachedEmbyLibraryFolders> {
    let guard = dispatcher.emby_library_folders_cache.read();
    guard.get(key).and_then(|entry| {
        if entry.cached_at.elapsed() <= EMBY_LIBRARY_FOLDERS_CACHE_TTL {
            Some(entry.clone())
        } else {
            None
        }
    })
}

pub(super) fn write_cached_emby_library_folders(
    dispatcher: &IntegrationDispatcher,
    key: EmbyLibraryFoldersKey,
    selectable: Option<Vec<(String, String)>>,
    virtual_folders: Option<Vec<(String, String)>>,
) {
    let mut guard = dispatcher.emby_library_folders_cache.write();
    guard.retain(|_, entry| entry.cached_at.elapsed() <= EMBY_LIBRARY_FOLDERS_CACHE_TTL);
    while !guard.contains_key(&key) && guard.len() >= EMBY_LIBRARY_FOLDERS_CACHE_MAX_ENTRIES {
        let Some(oldest_key) = guard
            .iter()
            .min_by_key(|(_, entry)| entry.cached_at)
            .map(|(k, _)| k.clone())
        else {
            break;
        };
        guard.remove(&oldest_key);
    }
    let now = Instant::now();
    let entry = guard
        .entry(key)
        .or_insert_with(|| CachedEmbyLibraryFolders {
            selectable: None,
            virtual_folders: None,
            cached_at: now,
        });
    if let Some(s) = selectable {
        entry.selectable = Some(s);
    }
    if let Some(v) = virtual_folders {
        entry.virtual_folders = Some(v);
    }
    entry.cached_at = now;
}

pub(super) fn match_from_cached_folders(
    item_path: &str,
    cached: &CachedEmbyLibraryFolders,
) -> Option<String> {
    if let Some(pairs) = cached.selectable.as_ref() {
        let matched = match_library_name_for_path(item_path, pairs);
        if !matched.is_empty() {
            return Some(matched);
        }
    }
    if let Some(vpairs) = cached.virtual_folders.as_ref() {
        return Some(match_library_name_for_path(item_path, vpairs));
    }
    None
}
