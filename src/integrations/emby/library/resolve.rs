use std::time::Duration;

use super::super::super::emby_dashboard::parse_virtual_folders;
use super::super::client::EmbyClient;
use super::cache::{
    get_emby_library_folders_lock, match_from_cached_folders, read_cached_emby_library_folders,
    write_cached_emby_library_folders, EmbyLibraryFoldersKey,
};
use super::matching::{
    extract_collection_folder_name, is_valid_emby_item_id, match_library_name_for_path,
    parse_selectable_media_folders,
};

pub(in crate::integrations) async fn resolve_emby_library_name(
    client: &EmbyClient<'_>,
    item_path: &str,
) -> String {
    if item_path.trim().is_empty() {
        return String::new();
    }
    let cache_key = EmbyLibraryFoldersKey {
        server_id: client.server_id.to_string(),
        server_type: client.server_type,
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
            let pairs = parse_selectable_media_folders(&arr);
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

pub(in crate::integrations::emby) async fn resolve_emby_library_name_via_ancestors(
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
    extract_collection_folder_name(&arr)
}
