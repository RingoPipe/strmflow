use super::super::cache::DashboardSnapshotValue;
use super::client::fetch_single_server_snapshot;
use super::mapping::dedup_poster_wall_items;
use super::types::SingleServerSnapshot;
use crate::integrations::emby::MAX_CONCURRENT_EMBY_SERVERS;
use crate::integrations::http::normalize_base_url;
use crate::integrations::IntegrationDispatcher;
use crate::models::{EmbyLibrarySummary, EmbyPosterItem, EmbyServerConfig};
use futures::stream::{self, StreamExt};
use std::collections::HashMap;

pub(super) fn build_snapshot_cache_key(
    servers: &[EmbyServerConfig],
    limit_per_server: usize,
) -> String {
    let mut parts = Vec::with_capacity(servers.len() + 1);
    parts.push(limit_per_server.to_string());
    for s in servers {
        if s.enabled && !s.host.trim().is_empty() && !s.api_key.trim().is_empty() {
            parts.push(format!(
                "{}|{:?}|{}|{}|{}",
                s.id,
                s.server_type,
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
