use std::sync::Arc;
use std::time::{Duration, Instant};

use super::super::emby_dashboard::parse_virtual_folders;
use super::super::IntegrationDispatcher;
use super::client::EmbyClient;

const EMBY_LIBRARY_FOLDERS_CACHE_MAX_ENTRIES: usize = 64;
const EMBY_LIBRARY_FOLDERS_CACHE_TTL: Duration = Duration::from_secs(60);

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub(in crate::integrations) struct EmbyLibraryFoldersKey {
    pub(super) server_id: String,
    pub(super) base_host: String,
}

#[derive(Debug, Clone)]
pub(in crate::integrations) struct CachedEmbyLibraryFolders {
    pub(super) selectable: Option<Vec<(String, String)>>,
    pub(super) virtual_folders: Option<Vec<(String, String)>>,
    pub(super) cached_at: Instant,
}

fn match_library_name_for_path(item_path: &str, folders: &[(String, String)]) -> String {
    let norm_item = item_path.trim().replace('\\', "/");
    if norm_item.is_empty() {
        return String::new();
    }
    let mut best: Option<(usize, &str)> = None;
    for (folder_path, lib_name) in folders {
        let norm_folder = folder_path.trim().replace('\\', "/");
        let trimmed = norm_folder.trim_end_matches('/');
        if trimmed.is_empty() || lib_name.trim().is_empty() {
            continue;
        }
        let norm_item_low = norm_item.to_ascii_lowercase();
        let trimmed_low = trimmed.to_ascii_lowercase();
        let matches = norm_item_low == trimmed_low
            || norm_item_low
                .strip_prefix(&trimmed_low)
                .is_some_and(|rest| rest.starts_with('/'));
        if matches && best.is_none_or(|(len, _)| trimmed.len() > len) {
            best = Some((trimmed.len(), lib_name.trim()));
        }
    }
    best.map(|(_, name)| name.to_string()).unwrap_or_default()
}

fn get_emby_library_folders_lock(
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

fn read_cached_emby_library_folders(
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

fn write_cached_emby_library_folders(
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

fn match_from_cached_folders(item_path: &str, cached: &CachedEmbyLibraryFolders) -> Option<String> {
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

pub(in crate::integrations) async fn resolve_emby_library_name(
    client: &EmbyClient<'_>,
    item_path: &str,
) -> String {
    if item_path.trim().is_empty() {
        return String::new();
    }
    let cache_key = EmbyLibraryFoldersKey {
        server_id: client.server_id.to_string(),
        base_host: client.base.to_string(),
    };

    if let Some(cached) = read_cached_emby_library_folders(client.dispatcher, &cache_key) {
        if let Some(matched) = match_from_cached_folders(item_path, &cached) {
            return matched;
        }
    }

    let key_lock = get_emby_library_folders_lock(client.dispatcher, &cache_key);
    let _flight_guard = key_lock.lock().await;

    let cached_after_lock = read_cached_emby_library_folders(client.dispatcher, &cache_key);
    if let Some(ref cached) = cached_after_lock {
        if let Some(matched) = match_from_cached_folders(item_path, cached) {
            return matched;
        }
    }

    let has_selectable = cached_after_lock
        .as_ref()
        .is_some_and(|c| c.selectable.is_some());
    if !has_selectable {
        if let Some(arr) = client
            .get_json_opt::<Vec<serde_json::Value>>(
                "/emby/Library/SelectableMediaFolders",
                &[],
                Duration::from_secs(5),
            )
            .await
        {
            let mut pairs = Vec::new();
            for lib in &arr {
                let name = lib.get("Name").and_then(|v| v.as_str()).unwrap_or_default();
                if let Some(subs) = lib.get("SubFolders").and_then(|v| v.as_array()) {
                    for sub in subs {
                        if let Some(p) = sub.get("Path").and_then(|v| v.as_str()) {
                            pairs.push((p.to_string(), name.to_string()));
                        }
                    }
                }
            }
            let matched = match_library_name_for_path(item_path, &pairs);
            write_cached_emby_library_folders(
                client.dispatcher,
                cache_key.clone(),
                Some(pairs),
                None,
            );
            if !matched.is_empty() {
                return matched;
            }
        }
    }

    let has_virtual = cached_after_lock
        .as_ref()
        .is_some_and(|c| c.virtual_folders.is_some());
    if !has_virtual {
        if let Some(arr) = client
            .get_json_opt::<Vec<serde_json::Value>>(
                "/emby/Library/VirtualFolders",
                &[],
                Duration::from_secs(5),
            )
            .await
        {
            let (_, loc_pairs) = parse_virtual_folders(arr);
            let pairs: Vec<(String, String)> = loc_pairs
                .into_iter()
                .map(|(loc, _, name)| (loc, name))
                .collect();
            let matched = match_library_name_for_path(item_path, &pairs);
            write_cached_emby_library_folders(client.dispatcher, cache_key, None, Some(pairs));
            return matched;
        }
    }
    String::new()
}

pub(super) fn is_valid_emby_item_id(id: &str) -> bool {
    let trimmed = id.trim();
    !trimmed.is_empty()
        && trimmed.len() <= 128
        && trimmed
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b == b'-' || b == b'_')
}

pub(super) async fn resolve_emby_library_name_via_ancestors(
    client: &EmbyClient<'_>,
    item_id: &str,
) -> String {
    let trimmed = item_id.trim();
    if !is_valid_emby_item_id(trimmed) {
        return String::new();
    }
    let path = format!("/emby/Items/{}/Ancestors", trimmed);
    let Some(arr) = client
        .get_json_opt::<Vec<serde_json::Value>>(&path, &[], Duration::from_secs(5))
        .await
    else {
        return String::new();
    };
    for anc in &arr {
        let typ = anc.get("Type").and_then(|v| v.as_str()).unwrap_or_default();
        if typ.eq_ignore_ascii_case("CollectionFolder") {
            if let Some(name) = anc
                .get("Name")
                .and_then(|v| v.as_str())
                .map(str::trim)
                .filter(|s| !s.is_empty())
            {
                return name.to_string();
            }
        }
    }
    String::new()
}
