use crate::models::{EmbyLibrarySummary, EmbyPosterItem, EmbyServerConfig};
use anyhow::{bail, Result};
use futures::stream::{self, StreamExt};
use std::collections::{HashMap, VecDeque};
use std::path::Path;
use std::sync::Arc;
use std::time::{Duration, Instant};

use super::emby::{EmbyClient, EmbyLibraryBrief, MAX_CONCURRENT_EMBY_SERVERS};
use super::http::{
    classify_reqwest_error, drain_and_discard, normalize_base_url, send_measured_deferred,
    validate_target_url, IntegrationOutcome, IntegrationTarget, MAX_DRAIN_BYTES,
};
use super::IntegrationDispatcher;

pub const MAX_EMBY_POSTER_BYTES: usize = 5 * 1024 * 1024;
const MAX_POSTER_CACHE_ENTRIES: usize = 256;
const MAX_POSTER_CACHE_BYTES: usize = 16 * 1024 * 1024;
const POSTER_CACHE_TTL: Duration = Duration::from_secs(1800);
const DASHBOARD_SNAPSHOT_TTL: Duration = Duration::from_secs(20);
const DASHBOARD_SNAPSHOT_STALE_FALLBACK_TTL: Duration = Duration::from_secs(300);
const MAX_SNAPSHOT_FETCH_LOCKS: usize = 32;
pub(super) const MAX_CONCURRENT_REMOTE_COVER_FETCHES: usize = 6;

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

pub(super) type DashboardSnapshotValue = (
    Vec<EmbyLibrarySummary>,
    Vec<EmbyPosterItem>,
    HashMap<String, (String, Option<String>)>,
);

#[derive(Default)]
pub(super) struct DashboardSnapshotCache {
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

    pub(super) fn get_fresh(&self, key: &str) -> Option<DashboardSnapshotValue> {
        if self.key != key {
            return None;
        }
        let cached_at = self.cached_at?;
        if cached_at.elapsed() <= self.fresh_ttl() {
            return self.value.clone();
        }
        None
    }

    pub(super) fn get_stale(&self, key: &str) -> Option<DashboardSnapshotValue> {
        if self.key != key {
            return None;
        }
        let cached_at = self.cached_at?;
        if cached_at.elapsed() <= self.stale_ttl() {
            return self.value.clone();
        }
        None
    }

    pub(super) fn get_fetch_lock(&mut self, key: &str) -> Arc<tokio::sync::Mutex<()>> {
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

    pub(super) fn put(&mut self, key: String, value: DashboardSnapshotValue) {
        self.key = key;
        self.cached_at = Some(Instant::now());
        self.value = Some(value);
    }

    pub(super) fn clear(&mut self) {
        self.key.clear();
        self.cached_at = None;
        self.value = None;
        self.fetch_locks
            .retain(|_, lock| Arc::strong_count(lock) > 1);
    }

    #[cfg(test)]
    pub(super) fn set_ttls_for_test(&mut self, fresh_ttl: Duration, stale_ttl: Duration) {
        self.fresh_ttl_override = Some(fresh_ttl);
        self.stale_ttl_override = Some(stale_ttl);
    }

    #[cfg(test)]
    pub(super) fn rewind_cached_at_for_test(&mut self, elapsed: Duration) {
        self.cached_at = Instant::now().checked_sub(elapsed);
    }
}

struct CachedPosterEntry {
    bytes: Vec<u8>,
    content_type: &'static str,
    cached_at: Instant,
}

#[derive(Default)]
pub(super) struct EmbyPosterCache {
    entries: HashMap<String, CachedPosterEntry>,
    order: VecDeque<String>,
    total_bytes: usize,
}

impl EmbyPosterCache {
    pub(super) fn clear(&mut self) {
        self.entries.clear();
        self.order.clear();
        self.total_bytes = 0;
    }

    pub(super) fn get_fresh(&mut self, key: &str) -> Option<(Vec<u8>, &'static str)> {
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

    pub(super) fn insert(&mut self, key: String, bytes: Vec<u8>, content_type: &'static str) {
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

pub(super) fn is_valid_poster_tag(tag: &str) -> bool {
    !tag.is_empty()
        && tag.len() <= 128
        && tag
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || c == '-' || c == '_')
}

pub(super) fn parse_virtual_folders(
    arr: Vec<serde_json::Value>,
) -> (Vec<EmbyLibraryBrief>, Vec<(String, String, String)>) {
    let mut libraries = Vec::with_capacity(arr.len());
    let mut lib_loc_pairs = Vec::new();
    for item in arr {
        let name = item
            .get("Name")
            .and_then(|v| v.as_str())
            .unwrap_or_default()
            .to_string();
        let item_id = item
            .get("ItemId")
            .and_then(|v| v.as_str())
            .unwrap_or_default()
            .to_string();
        let locations: Vec<String> = item
            .get("Locations")
            .and_then(|v| v.as_array())
            .map(|a| {
                a.iter()
                    .filter_map(|x| x.as_str().map(String::from))
                    .collect()
            })
            .unwrap_or_default();
        for loc in &locations {
            lib_loc_pairs.push((
                normalize_base_url(loc).to_string(),
                item_id.clone(),
                name.clone(),
            ));
        }
        libraries.push(EmbyLibraryBrief {
            name,
            item_id,
            locations,
        });
    }
    (libraries, lib_loc_pairs)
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

fn dedup_poster_wall_items(items: Vec<EmbyPosterItem>) -> Vec<EmbyPosterItem> {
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

pub(super) fn peek_cached_emby_title_posters(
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

pub(super) async fn fetch_emby_dashboard_snapshot_cached(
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

pub(super) async fn fetch_emby_dashboard_snapshot(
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

pub(super) fn validate_poster_content_type(raw: Option<&str>) -> Result<&'static str> {
    let Some(value) = raw else {
        bail!("Emby 海报缺少 Content-Type 响应头");
    };
    let media_type = value
        .split(';')
        .next()
        .unwrap_or("")
        .trim()
        .to_ascii_lowercase();
    match media_type.as_str() {
        "image/jpeg" => Ok("image/jpeg"),
        "image/png" => Ok("image/png"),
        "image/webp" => Ok("image/webp"),
        "image/gif" => Ok("image/gif"),
        "image/avif" => Ok("image/avif"),
        _ => bail!("不支持的 Emby 海报 Content-Type: {}", value),
    }
}

pub(super) async fn proxy_emby_poster(
    dispatcher: &IntegrationDispatcher,
    srv: &EmbyServerConfig,
    item_id: &str,
) -> Result<(Vec<u8>, &'static str)> {
    proxy_emby_poster_with_options(dispatcher, srv, item_id, None, false).await
}

pub(super) async fn proxy_emby_poster_cached(
    dispatcher: &IntegrationDispatcher,
    srv: &EmbyServerConfig,
    item_id: &str,
    tag: Option<&str>,
    prefer_webp: bool,
) -> Result<(Vec<u8>, &'static str)> {
    proxy_emby_poster_with_options(dispatcher, srv, item_id, tag, prefer_webp).await
}

pub(super) fn get_poster_fetch_lock(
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

pub(super) async fn proxy_emby_image_variant(
    dispatcher: &IntegrationDispatcher,
    srv: &EmbyServerConfig,
    item_id: &str,
    variant: &str,
    max_width: u32,
    quality: u32,
) -> Result<(Vec<u8>, &'static str)> {
    if item_id.is_empty()
        || !item_id
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || c == '-' || c == '_')
    {
        bail!("非法 Emby ItemId");
    }
    let clean_variant = match variant {
        "Backdrop/0" | "Thumb" | "Primary" => variant,
        other => bail!("不支持的 Emby 图片类型: {}", other),
    };
    let base_host = normalize_base_url(&srv.host);
    let target_url = format!(
        "{}/emby/Items/{}/Images/{}",
        base_host, item_id, clean_variant
    );
    dispatcher.validate_outbound_url(&target_url)?;

    let cache_key = format!(
        "emby_img|{}|{}|{}|{}|{}|{}",
        srv.id, base_host, item_id, clean_variant, max_width, quality
    );
    if let Some(hit) = dispatcher.poster_cache.lock().get_fresh(&cache_key) {
        return Ok(hit);
    }

    let key_lock = get_poster_fetch_lock(dispatcher, &cache_key);
    let _flight_guard = key_lock.lock().await;
    if let Some(hit) = dispatcher.poster_cache.lock().get_fresh(&cache_key) {
        return Ok(hit);
    }

    let _permit = dispatcher
        .remote_cover_semaphore
        .acquire()
        .await
        .map_err(|_| anyhow::anyhow!("远端封面并发控制已关闭"))?;

    let client = EmbyClient::from_server(dispatcher, srv);
    let path = format!("/emby/Items/{}/Images/{}", item_id, clean_variant);
    let max_w_str = max_width.to_string();
    let qual_str = quality.to_string();
    let query = vec![
        ("maxWidth", max_w_str.as_str()),
        ("quality", qual_str.as_str()),
    ];
    let (mut resp, mut pending_metric) = client
        .get(&path, &query, Some(Duration::from_secs(10)))
        .await?;
    if !resp.status().is_success() {
        let status = resp.status();
        drain_and_discard(resp, MAX_DRAIN_BYTES).await;
        bail!("Emby {} 拉取失败 HTTP {}", clean_variant, status);
    }
    let mut ctype_headers = resp.headers().get_all(reqwest::header::CONTENT_TYPE).iter();
    let first_ctype = ctype_headers.next();
    if ctype_headers.next().is_some() {
        if let Some(m) = pending_metric.take() {
            m.record(IntegrationOutcome::AppError);
        }
        bail!("Emby 图片返回多个 Content-Type 响应头");
    }
    let ctype = match validate_poster_content_type(first_ctype.and_then(|v| v.to_str().ok())) {
        Ok(ct) => ct,
        Err(e) => {
            if let Some(m) = pending_metric.take() {
                m.record(IntegrationOutcome::AppError);
            }
            return Err(e);
        }
    };
    if let Some(content_len) = resp.content_length() {
        if content_len > MAX_EMBY_POSTER_BYTES as u64 {
            if let Some(m) = pending_metric.take() {
                m.record(IntegrationOutcome::AppError);
            }
            bail!("Emby 图片响应体过大 ({} bytes)", content_len);
        }
    }
    let initial_cap = resp
        .content_length()
        .map(|len| (len as usize).min(128 * 1024))
        .unwrap_or(0);
    let mut bytes = Vec::with_capacity(initial_cap);
    loop {
        match resp.chunk().await {
            Ok(Some(chunk)) => {
                if bytes.len().saturating_add(chunk.len()) > MAX_EMBY_POSTER_BYTES {
                    if let Some(m) = pending_metric.take() {
                        m.record(IntegrationOutcome::AppError);
                    }
                    bail!("Emby 图片响应体超过大小限制");
                }
                bytes.extend_from_slice(&chunk);
            }
            Ok(None) => break,
            Err(e) => {
                if let Some(m) = pending_metric.take() {
                    m.record(classify_reqwest_error(&e));
                }
                return Err(e.without_url().into());
            }
        }
    }
    if bytes.is_empty() {
        if let Some(m) = pending_metric.take() {
            m.record(IntegrationOutcome::AppError);
        }
        bail!("Emby {} 返回空图片", clean_variant);
    }
    if let Some(m) = pending_metric.take() {
        m.record(IntegrationOutcome::Success);
    }
    dispatcher
        .poster_cache
        .lock()
        .insert(cache_key, bytes.clone(), ctype);
    Ok((bytes, ctype))
}

pub(super) async fn fetch_cached_image_url_unlocked(
    dispatcher: &IntegrationDispatcher,
    client: &reqwest::Client,
    target: IntegrationTarget,
    cache_key: &str,
    url: &str,
) -> Result<(Vec<u8>, &'static str)> {
    validate_target_url(dispatcher, target, url).inspect_err(|e| {
        tracing::warn!(
            target = target.as_str(),
            error = %e,
            "Remote image request blocked by outbound policy"
        );
    })?;
    let req = client.get(url).timeout(Duration::from_secs(10));
    let (mut resp, mut pending_metric) =
        send_measured_deferred(target, req).await.map_err(|e| {
            let sanitized = e.without_url();
            tracing::warn!(
                target = target.as_str(),
                error = %sanitized,
                "Remote image request failed"
            );
            anyhow::anyhow!("远端图片请求失败: {}", sanitized)
        })?;
    if !resp.status().is_success() {
        let status = resp.status();
        tracing::warn!(
            target = target.as_str(),
            status = status.as_u16(),
            "Remote image request returned non-success status"
        );
        drain_and_discard(resp, MAX_DRAIN_BYTES).await;
        bail!("远端图片 HTTP {}", status);
    }
    let mut ctype_headers = resp.headers().get_all(reqwest::header::CONTENT_TYPE).iter();
    let first_ctype = ctype_headers.next();
    if ctype_headers.next().is_some() {
        if let Some(m) = pending_metric.take() {
            m.record(IntegrationOutcome::AppError);
        }
        tracing::warn!(
            target = target.as_str(),
            "Remote image response contained multiple Content-Type headers"
        );
        bail!("远端图片返回多个 Content-Type 响应头");
    }
    let ctype = match validate_poster_content_type(first_ctype.and_then(|v| v.to_str().ok())) {
        Ok(ct) => ct,
        Err(e) => {
            if let Some(m) = pending_metric.take() {
                m.record(IntegrationOutcome::AppError);
            }
            tracing::warn!(
                target = target.as_str(),
                error = %e,
                "Remote image response had invalid Content-Type"
            );
            return Err(e);
        }
    };
    if ctype == "image/avif" {
        if let Some(m) = pending_metric.take() {
            m.record(IntegrationOutcome::AppError);
        }
        tracing::warn!(
            target = target.as_str(),
            content_type = ctype,
            "Remote image format is not supported for notification cover"
        );
        bail!("远端图片格式 image/avif 不适用于通知封面");
    }
    if let Some(content_len) = resp.content_length() {
        if content_len > MAX_EMBY_POSTER_BYTES as u64 {
            if let Some(m) = pending_metric.take() {
                m.record(IntegrationOutcome::AppError);
            }
            tracing::warn!(
                target = target.as_str(),
                content_length = content_len,
                "Remote image exceeded Content-Length size limit"
            );
            bail!("远端图片过大 ({} bytes)", content_len);
        }
    }
    let mut bytes = Vec::with_capacity(
        resp.content_length()
            .map(|l| (l as usize).min(128 * 1024))
            .unwrap_or(0),
    );
    loop {
        match resp.chunk().await {
            Ok(Some(chunk)) => {
                if bytes.len().saturating_add(chunk.len()) > MAX_EMBY_POSTER_BYTES {
                    if let Some(m) = pending_metric.take() {
                        m.record(IntegrationOutcome::AppError);
                    }
                    tracing::warn!(
                        target = target.as_str(),
                        "Remote image body exceeded maximum byte limit"
                    );
                    bail!("远端图片超过大小限制");
                }
                bytes.extend_from_slice(&chunk);
            }
            Ok(None) => break,
            Err(e) => {
                if let Some(m) = pending_metric.take() {
                    m.record(classify_reqwest_error(&e));
                }
                let sanitized = e.without_url();
                tracing::warn!(
                    target = target.as_str(),
                    error = %sanitized,
                    "Remote image body read failed"
                );
                return Err(sanitized.into());
            }
        }
    }
    if bytes.is_empty() {
        if let Some(m) = pending_metric.take() {
            m.record(IntegrationOutcome::AppError);
        }
        tracing::warn!(
            target = target.as_str(),
            "Remote image response body was empty"
        );
        bail!("远端图片为空");
    }
    if let Some(m) = pending_metric.take() {
        m.record(IntegrationOutcome::Success);
    }
    dispatcher
        .poster_cache
        .lock()
        .insert(cache_key.to_string(), bytes.clone(), ctype);
    Ok((bytes, ctype))
}

pub(super) async fn fetch_cached_image_url(
    dispatcher: &IntegrationDispatcher,
    client: &reqwest::Client,
    target: IntegrationTarget,
    cache_key: &str,
    url: &str,
) -> Result<(Vec<u8>, &'static str)> {
    if let Some(hit) = dispatcher.poster_cache.lock().get_fresh(cache_key) {
        return Ok(hit);
    }
    validate_target_url(dispatcher, target, url).inspect_err(|e| {
        tracing::warn!(
            target = target.as_str(),
            error = %e,
            "Remote image request blocked by outbound policy"
        );
    })?;
    let key_lock = get_poster_fetch_lock(dispatcher, cache_key);
    let _flight_guard = key_lock.lock().await;
    if let Some(hit) = dispatcher.poster_cache.lock().get_fresh(cache_key) {
        return Ok(hit);
    }
    let _permit = dispatcher
        .remote_cover_semaphore
        .acquire()
        .await
        .map_err(|_| anyhow::anyhow!("远端封面并发控制已关闭"))?;
    fetch_cached_image_url_unlocked(dispatcher, client, target, cache_key, url).await
}

async fn proxy_emby_poster_with_options(
    dispatcher: &IntegrationDispatcher,
    srv: &EmbyServerConfig,
    item_id: &str,
    tag: Option<&str>,
    prefer_webp: bool,
) -> Result<(Vec<u8>, &'static str)> {
    if item_id.is_empty()
        || !item_id
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || c == '-' || c == '_')
    {
        bail!("非法 Emby ItemId");
    }
    let base_host = normalize_base_url(&srv.host);
    let target_url = format!("{}/emby/Items/{}/Images/Primary", base_host, item_id);
    dispatcher.validate_outbound_url(&target_url)?;

    let clean_tag = tag.map(str::trim).filter(|t| is_valid_poster_tag(t));
    let cache_key = format!(
        "{}|{}|{}|{}|{}",
        srv.id,
        base_host,
        item_id,
        clean_tag.unwrap_or(""),
        if prefer_webp { "webp240" } else { "raw340" }
    );
    if let Some(hit) = dispatcher.poster_cache.lock().get_fresh(&cache_key) {
        return Ok(hit);
    }

    let key_lock = get_poster_fetch_lock(dispatcher, &cache_key);
    let _flight_guard = key_lock.lock().await;
    if let Some(hit) = dispatcher.poster_cache.lock().get_fresh(&cache_key) {
        return Ok(hit);
    }

    let _permit = dispatcher
        .remote_cover_semaphore
        .acquire()
        .await
        .map_err(|_| anyhow::anyhow!("远端封面并发控制已关闭"))?;

    let client = EmbyClient::from_server(dispatcher, srv);
    let path = format!("/emby/Items/{}/Images/Primary", item_id);
    let mut query: Vec<(&str, &str)> = if prefer_webp {
        vec![("maxWidth", "240"), ("quality", "80"), ("format", "webp")]
    } else {
        vec![("maxWidth", "340"), ("quality", "85")]
    };
    if let Some(t) = clean_tag {
        query.push(("tag", t));
    }
    let (mut resp, mut pending_metric) = client
        .get(&path, &query, Some(Duration::from_secs(10)))
        .await?;
    if !resp.status().is_success() {
        let status = resp.status();
        drain_and_discard(resp, MAX_DRAIN_BYTES).await;
        bail!("Emby 海报拉取失败 HTTP {}", status);
    }

    let mut ctype_headers = resp.headers().get_all(reqwest::header::CONTENT_TYPE).iter();
    let first_ctype = ctype_headers.next();
    if ctype_headers.next().is_some() {
        if let Some(m) = pending_metric.take() {
            m.record(IntegrationOutcome::AppError);
        }
        bail!("Emby 海报返回多个 Content-Type 响应头");
    }
    let ctype = match validate_poster_content_type(first_ctype.and_then(|v| v.to_str().ok())) {
        Ok(ct) => ct,
        Err(e) => {
            if let Some(m) = pending_metric.take() {
                m.record(IntegrationOutcome::AppError);
            }
            return Err(e);
        }
    };

    if let Some(content_len) = resp.content_length() {
        if content_len > MAX_EMBY_POSTER_BYTES as u64 {
            if let Some(m) = pending_metric.take() {
                m.record(IntegrationOutcome::AppError);
            }
            bail!(
                "Emby 海报响应体过大 ({} bytes > {} bytes)",
                content_len,
                MAX_EMBY_POSTER_BYTES
            );
        }
    }

    let initial_cap = resp
        .content_length()
        .map(|len| (len as usize).min(64 * 1024))
        .unwrap_or(0);
    let mut bytes = Vec::with_capacity(initial_cap);
    loop {
        match resp.chunk().await {
            Ok(Some(chunk)) => {
                if bytes.len().saturating_add(chunk.len()) > MAX_EMBY_POSTER_BYTES {
                    if let Some(m) = pending_metric.take() {
                        m.record(IntegrationOutcome::AppError);
                    }
                    bail!(
                        "Emby 海报响应体超过大小限制 ({} bytes)",
                        MAX_EMBY_POSTER_BYTES
                    );
                }
                bytes.extend_from_slice(&chunk);
            }
            Ok(None) => break,
            Err(e) => {
                if let Some(m) = pending_metric.take() {
                    m.record(classify_reqwest_error(&e));
                }
                return Err(e.without_url().into());
            }
        }
    }
    if bytes.is_empty() {
        if let Some(m) = pending_metric.take() {
            m.record(IntegrationOutcome::AppError);
        }
        bail!("Emby 海报返回空图片");
    }
    if let Some(m) = pending_metric.take() {
        m.record(IntegrationOutcome::Success);
    }
    dispatcher
        .poster_cache
        .lock()
        .insert(cache_key, bytes.clone(), ctype);
    Ok((bytes, ctype))
}

pub(super) fn normalize_media_title_key(raw: &str) -> String {
    let mut s = raw.trim().to_string();
    if s.ends_with(')') && s.len() > 7 {
        if let Some(pos) = s.rfind('(') {
            let inside = &s[pos + 1..s.len() - 1];
            if inside.len() == 4 && inside.chars().all(|c| c.is_ascii_digit()) {
                s = s[..pos].trim().to_string();
            }
        }
    }
    s.chars()
        .filter(|c| {
            !c.is_whitespace()
                && !matches!(
                    c,
                    '.' | '_'
                        | '-'
                        | '!'
                        | '！'
                        | '【'
                        | '】'
                        | '「'
                        | '」'
                        | '『'
                        | '』'
                        | ':'
                        | '：'
                        | '～'
                        | '~'
                        | '·'
                )
        })
        .flat_map(|c| c.to_lowercase())
        .collect()
}

#[cfg(test)]
mod poster_wall_dedup_tests {
    use super::{dedup_poster_wall_items, EmbyPosterItem};

    fn make_item(id: &str, name: &str, item_type: &str, has_img: bool) -> EmbyPosterItem {
        EmbyPosterItem {
            server_id: "srv1".into(),
            server_name: "Emby".into(),
            emby_server_uid: "uid".into(),
            item_id: id.into(),
            name: name.into(),
            item_type: item_type.into(),
            year: Some(2020),
            rating: Some(8.3),
            child_count: Some(12),
            library_id: "lib1".into(),
            library_name: "国漫".into(),
            date_created: "2026-12-15T00:00:00Z".into(),
            has_primary_image: has_img,
            poster_url: has_img.then(|| format!("/api/emby/poster/srv1/{}", id)),
            emby_web_url: None,
        }
    }

    #[test]
    fn dedup_keeps_newest_and_upgrades_missing_poster() {
        let items = vec![
            make_item("new-1", "武神主宰", "Series", false),
            make_item("other-1", "永夜之王", "Series", true),
            make_item("old-2", "武神主宰 (2020)", "Series", true),
            make_item("old-3", "武神主宰", "Series", true),
            make_item("movie-1", "武神主宰", "Movie", true),
        ];
        let deduped = dedup_poster_wall_items(items);
        assert_eq!(deduped.len(), 3);
        assert_eq!(deduped[0].item_id, "new-1");
        assert!(deduped[0].has_primary_image);
        assert_eq!(
            deduped[0].poster_url.as_deref(),
            Some("/api/emby/poster/srv1/old-2")
        );
        assert_eq!(deduped[1].item_id, "other-1");
        assert_eq!(deduped[2].item_id, "movie-1");
    }
}
