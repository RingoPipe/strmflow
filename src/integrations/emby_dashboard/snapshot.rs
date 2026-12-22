use crate::models::{EmbyLibrarySummary, EmbyPosterItem, EmbyServerConfig};
use futures::stream::{self, StreamExt};
use std::collections::HashMap;
use std::path::Path;
use std::time::Duration;

use super::super::emby::{EmbyClient, MAX_CONCURRENT_EMBY_SERVERS};
use super::super::http::normalize_base_url;
use super::super::IntegrationDispatcher;
use super::cache::DashboardSnapshotValue;
use super::formatting::{is_valid_poster_tag, normalize_media_title_key, parse_virtual_folders};

type TitlePosterEntry = (String, (String, Option<String>));
type ServerSnapshot = (
    EmbyLibrarySummary,
    Vec<EmbyPosterItem>,
    Vec<TitlePosterEntry>,
);

struct SingleServerSnapshot {
    snapshot: ServerSnapshot,
    complete: bool,
}

async fn fetch_system_info(client: &EmbyClient<'_>) -> Option<serde_json::Value> {
    client
        .get_json_opt("/emby/System/Info", &[], Duration::from_secs(6))
        .await
}

async fn fetch_item_counts(client: &EmbyClient<'_>) -> Option<serde_json::Value> {
    client
        .get_json_opt("/emby/Items/Counts", &[], Duration::from_secs(6))
        .await
}

async fn fetch_virtual_folders(client: &EmbyClient<'_>) -> Option<Vec<serde_json::Value>> {
    client
        .get_json_opt("/emby/Library/VirtualFolders", &[], Duration::from_secs(6))
        .await
}

async fn fetch_latest_poster_items(client: &EmbyClient<'_>) -> Option<serde_json::Value> {
    client
        .get_json_opt(
            "/emby/Items",
            &[
                ("IncludeItemTypes", "Series,Movie"),
                ("Recursive", "true"),
                ("SortBy", "DateLastContentAdded,DateCreated,SortName"),
                ("SortOrder", "Descending"),
                ("Limit", "300"),
                (
                    "Fields",
                    "DateCreated,DateLastContentAdded,ProductionYear,CommunityRating,RecursiveItemCount,ChildCount,ImageTags,Path",
                ),
            ],
            Duration::from_secs(10),
        )
        .await
}

fn build_poster_item(
    srv: &EmbyServerConfig,
    web_base: &str,
    emby_uid: &str,
    lib_loc_pairs: &[(String, String, String)],
    it: &serde_json::Value,
) -> Option<(EmbyPosterItem, Vec<TitlePosterEntry>)> {
    let iid = it.get("Id").and_then(|x| x.as_str()).unwrap_or_default();
    let name = it.get("Name").and_then(|x| x.as_str()).unwrap_or_default();
    if iid.is_empty() || name.is_empty() {
        return None;
    }
    let primary_tag = it
        .get("ImageTags")
        .and_then(|x| x.get("Primary"))
        .and_then(|x| x.as_str())
        .map(str::trim)
        .filter(|s| !s.is_empty());
    let has_primary = primary_tag.is_some();
    let poster_url = primary_tag.map(|tag| {
        if is_valid_poster_tag(tag) {
            format!("/api/emby/poster/{}/{}?tag={}", srv.id, iid, tag)
        } else {
            format!("/api/emby/poster/{}/{}", srv.id, iid)
        }
    });
    let emby_web_url = Some(format!(
        "{}/web/index.html#!/item?id={}&serverId={}",
        web_base, iid, emby_uid
    ));

    let path_str = it.get("Path").and_then(|x| x.as_str()).unwrap_or_default();
    let mut title_entries = Vec::new();
    if let Some(ref pu) = poster_url {
        let norm_k = normalize_media_title_key(name);
        if !norm_k.is_empty() {
            title_entries.push((norm_k, (pu.clone(), emby_web_url.clone())));
        }
        if let Some(folder_seg) = Path::new(path_str).file_name().and_then(|s| s.to_str()) {
            let folder_key = normalize_media_title_key(folder_seg);
            if !folder_key.is_empty() {
                title_entries.push((folder_key, (pu.clone(), emby_web_url.clone())));
            }
        }
    }

    let (library_id, library_name) = lib_loc_pairs
        .iter()
        .find(|(loc, _, _)| !loc.is_empty() && path_str.starts_with(loc))
        .map(|(_, lid, ln)| (lid.clone(), ln.clone()))
        .unwrap_or_default();

    let item = EmbyPosterItem {
        server_id: srv.id.clone(),
        server_name: srv.name.clone(),
        emby_server_uid: emby_uid.to_string(),
        item_id: iid.to_string(),
        name: name.to_string(),
        item_type: it
            .get("Type")
            .and_then(|x| x.as_str())
            .unwrap_or("Series")
            .to_string(),
        year: it.get("ProductionYear").and_then(|x| x.as_i64()),
        rating: it.get("CommunityRating").and_then(|x| x.as_f64()),
        child_count: it
            .get("RecursiveItemCount")
            .or_else(|| it.get("ChildCount"))
            .and_then(|x| x.as_i64()),
        library_id,
        library_name,
        date_created: it
            .get("DateCreated")
            .and_then(|x| x.as_str())
            .unwrap_or_default()
            .to_string(),
        has_primary_image: has_primary,
        poster_url,
        emby_web_url,
    };
    Some((item, title_entries))
}

pub(super) fn dedup_poster_wall_items(items: Vec<EmbyPosterItem>) -> Vec<EmbyPosterItem> {
    let mut out: Vec<EmbyPosterItem> = Vec::with_capacity(items.len());
    let mut seen: HashMap<(String, String, String, String, Option<i64>), usize> =
        HashMap::with_capacity(items.len());
    for item in items {
        let title_key = normalize_media_title_key(&item.name);
        let dedup_key = (
            item.server_id.clone(),
            item.library_name.trim().to_ascii_lowercase(),
            if title_key.is_empty() {
                item.item_id.clone()
            } else {
                title_key
            },
            item.item_type.trim().to_ascii_lowercase(),
            item.year,
        );
        if let Some(&existing_idx) = seen.get(&dedup_key) {
            if !out[existing_idx].has_primary_image && item.has_primary_image {
                out[existing_idx].has_primary_image = true;
                out[existing_idx].poster_url = item.poster_url;
            }
            continue;
        }
        seen.insert(dedup_key, out.len());
        out.push(item);
    }
    out
}

async fn fetch_single_server_snapshot(
    dispatcher: &IntegrationDispatcher,
    srv: EmbyServerConfig,
    limit_per_server: usize,
) -> Option<SingleServerSnapshot> {
    let client = EmbyClient::from_server(dispatcher, &srv);
    let web_base = if !srv.public_host.trim().is_empty() {
        normalize_base_url(&srv.public_host)
    } else {
        client.base()
    };
    client.validated_url("/emby/System/Info").ok()?;

    let (info_v, counts_v, vfolders_v, items_v) = tokio::join!(
        fetch_system_info(&client),
        fetch_item_counts(&client),
        fetch_virtual_folders(&client),
        fetch_latest_poster_items(&client),
    );
    let info = info_v?;
    let complete = counts_v.is_some() && vfolders_v.is_some() && items_v.is_some();
    let counts = counts_v.unwrap_or(serde_json::Value::Null);
    let emby_uid = info
        .get("Id")
        .and_then(|v| v.as_str())
        .unwrap_or_default()
        .to_string();
    let fallback_name = info
        .get("ServerName")
        .and_then(|v| v.as_str())
        .unwrap_or(&srv.name);
    let (libraries, lib_loc_pairs) = vfolders_v.map(parse_virtual_folders).unwrap_or_default();

    let summary = EmbyLibrarySummary {
        server_id: srv.id.clone(),
        server_name: if !srv.name.trim().is_empty() {
            srv.name.clone()
        } else {
            fallback_name.to_string()
        },
        public_host: web_base.to_string(),
        emby_server_uid: emby_uid.clone(),
        movie_count: counts
            .get("MovieCount")
            .and_then(|v| v.as_i64())
            .unwrap_or(0),
        series_count: counts
            .get("SeriesCount")
            .and_then(|v| v.as_i64())
            .unwrap_or(0),
        episode_count: counts
            .get("EpisodeCount")
            .and_then(|v| v.as_i64())
            .unwrap_or(0),
        libraries,
    };

    let mut server_wall = Vec::new();
    let mut server_title_posters = Vec::new();
    if let Some(arr) = items_v
        .as_ref()
        .and_then(|v| v.get("Items"))
        .and_then(|x| x.as_array())
    {
        for it in arr {
            if let Some((poster, titles)) =
                build_poster_item(&srv, web_base, &emby_uid, &lib_loc_pairs, it)
            {
                server_title_posters.extend(titles);
                server_wall.push(poster);
            }
        }
        server_wall = dedup_poster_wall_items(server_wall);
        server_wall.sort_by_key(|a| !a.has_primary_image);
        server_wall.truncate(limit_per_server);
    }

    Some(SingleServerSnapshot {
        snapshot: (summary, server_wall, server_title_posters),
        complete,
    })
}

fn build_snapshot_cache_key(servers: &[EmbyServerConfig], limit_per_server: usize) -> String {
    let mut parts = Vec::with_capacity(servers.len() + 1);
    parts.push(limit_per_server.to_string());
    for s in servers {
        if s.enabled && !s.host.trim().is_empty() && !s.api_key.trim().is_empty() {
            parts.push(format!(
                "{}|{}|{}|{}",
                s.id,
                normalize_base_url(&s.host),
                normalize_base_url(&s.public_host),
                s.name
            ));
        }
    }
    parts.join(";")
}

pub(in crate::integrations) fn peek_cached_emby_title_posters(
    dispatcher: &IntegrationDispatcher,
    servers: &[EmbyServerConfig],
    limit_per_server: usize,
) -> Option<HashMap<String, (String, Option<String>)>> {
    let cache_key = build_snapshot_cache_key(servers, limit_per_server);
    dispatcher
        .dashboard_snapshot_cache
        .lock()
        .get_fresh(&cache_key)
        .map(|(_, _, title_posters)| title_posters)
}

pub(in crate::integrations) async fn fetch_emby_dashboard_snapshot_cached(
    dispatcher: &IntegrationDispatcher,
    servers: &[EmbyServerConfig],
    limit_per_server: usize,
    force_refresh: bool,
) -> DashboardSnapshotValue {
    let cache_key = build_snapshot_cache_key(servers, limit_per_server);
    if !force_refresh {
        if let Some(hit) = dispatcher
            .dashboard_snapshot_cache
            .lock()
            .get_fresh(&cache_key)
        {
            return hit;
        }
    }

    let flight_lock = dispatcher
        .dashboard_snapshot_cache
        .lock()
        .get_fetch_lock(&cache_key);
    let _flight_guard = flight_lock.lock().await;

    if !force_refresh {
        if let Some(hit) = dispatcher
            .dashboard_snapshot_cache
            .lock()
            .get_fresh(&cache_key)
        {
            return hit;
        }
    }

    let (fresh, complete) =
        fetch_emby_dashboard_snapshot_with_status(dispatcher, servers, limit_per_server).await;
    if complete && !fresh.0.is_empty() {
        dispatcher
            .dashboard_snapshot_cache
            .lock()
            .put(cache_key, fresh.clone());
        return fresh;
    }

    if !complete {
        if let Some(stale) = dispatcher
            .dashboard_snapshot_cache
            .lock()
            .get_stale(&cache_key)
        {
            tracing::warn!(
                "Emby dashboard snapshot fetch was incomplete; serving stale cached snapshot"
            );
            return stale;
        }
    }

    fresh
}

async fn fetch_emby_dashboard_snapshot_with_status(
    dispatcher: &IntegrationDispatcher,
    servers: &[EmbyServerConfig],
    limit_per_server: usize,
) -> (DashboardSnapshotValue, bool) {
    let enabled_servers: Vec<EmbyServerConfig> = servers
        .iter()
        .filter(|s| s.enabled && !s.host.trim().is_empty() && !s.api_key.trim().is_empty())
        .cloned()
        .collect();
    let expected_servers = enabled_servers.len();

    let per_server_results: Vec<Option<SingleServerSnapshot>> = stream::iter(enabled_servers)
        .map(|srv| fetch_single_server_snapshot(dispatcher, srv, limit_per_server))
        .buffered(MAX_CONCURRENT_EMBY_SERVERS)
        .collect()
        .await;

    let mut summaries = Vec::new();
    let mut latest_items = Vec::new();
    let mut title_poster_map: HashMap<String, (String, Option<String>)> = HashMap::new();
    let mut complete_servers = 0usize;
    for result in per_server_results.into_iter().flatten() {
        if result.complete {
            complete_servers += 1;
        }
        let (summary, server_wall, server_title_posters) = result.snapshot;
        summaries.push(summary);
        latest_items.extend(server_wall);
        for (k, v) in server_title_posters {
            title_poster_map.entry(k).or_insert(v);
        }
    }
    latest_items = dedup_poster_wall_items(latest_items);
    let complete = expected_servers > 0 && complete_servers == expected_servers;
    ((summaries, latest_items, title_poster_map), complete)
}

pub(in crate::integrations) async fn fetch_emby_dashboard_snapshot(
    dispatcher: &IntegrationDispatcher,
    servers: &[EmbyServerConfig],
    limit_per_server: usize,
) -> (
    Vec<EmbyLibrarySummary>,
    Vec<EmbyPosterItem>,
    HashMap<String, (String, Option<String>)>,
) {
    fetch_emby_dashboard_snapshot_with_status(dispatcher, servers, limit_per_server)
        .await
        .0
}
