use crate::models::{EmbyLibrarySummary, EmbyPosterItem, EmbyServerConfig};
use anyhow::{bail, Result};
use futures::stream::{self, StreamExt};
use std::collections::HashMap;
use std::path::Path;
use std::time::Duration;

use super::emby::{EmbyClient, EmbyLibraryBrief, MAX_CONCURRENT_EMBY_SERVERS};
use super::http::normalize_base_url;
use super::IntegrationDispatcher;

pub const MAX_EMBY_POSTER_BYTES: usize = 5 * 1024 * 1024;

type TitlePosterEntry = (String, (String, Option<String>));
type ServerSnapshot = (
    EmbyLibrarySummary,
    Vec<EmbyPosterItem>,
    Vec<TitlePosterEntry>,
);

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

async fn fetch_item_counts(client: &EmbyClient<'_>) -> serde_json::Value {
    client
        .get_json_opt("/emby/Items/Counts", &[], Duration::from_secs(6))
        .await
        .unwrap_or(serde_json::Value::Null)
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
    let has_primary = it
        .get("ImageTags")
        .and_then(|x| x.get("Primary"))
        .and_then(|x| x.as_str())
        .is_some_and(|s| !s.is_empty());
    let poster_url = has_primary.then(|| format!("/api/emby/poster/{}/{}", srv.id, iid));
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

async fn fetch_single_server_snapshot(
    dispatcher: &IntegrationDispatcher,
    srv: EmbyServerConfig,
    limit_per_server: usize,
) -> Option<ServerSnapshot> {
    let client = EmbyClient::from_server(dispatcher, &srv);
    let web_base = if !srv.public_host.trim().is_empty() {
        normalize_base_url(&srv.public_host)
    } else {
        client.base()
    };
    client.validated_url("/emby/System/Info").ok()?;

    let (info_v, counts, vfolders_v, items_v) = tokio::join!(
        fetch_system_info(&client),
        fetch_item_counts(&client),
        fetch_virtual_folders(&client),
        fetch_latest_poster_items(&client),
    );
    let info = info_v?;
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
        server_wall.sort_by_key(|a| !a.has_primary_image);
        server_wall.truncate(limit_per_server);
    }

    Some((summary, server_wall, server_title_posters))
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
    let enabled_servers: Vec<EmbyServerConfig> = servers
        .iter()
        .filter(|s| s.enabled && !s.host.trim().is_empty() && !s.api_key.trim().is_empty())
        .cloned()
        .collect();

    let per_server_results: Vec<Option<ServerSnapshot>> = stream::iter(enabled_servers)
        .map(|srv| fetch_single_server_snapshot(dispatcher, srv, limit_per_server))
        .buffered(MAX_CONCURRENT_EMBY_SERVERS)
        .collect()
        .await;

    let mut summaries = Vec::new();
    let mut latest_items = Vec::new();
    let mut title_poster_map: HashMap<String, (String, Option<String>)> = HashMap::new();
    for (summary, server_wall, server_title_posters) in per_server_results.into_iter().flatten() {
        summaries.push(summary);
        latest_items.extend(server_wall);
        for (k, v) in server_title_posters {
            title_poster_map.entry(k).or_insert(v);
        }
    }
    (summaries, latest_items, title_poster_map)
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
    if item_id.is_empty()
        || !item_id
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || c == '-' || c == '_')
    {
        bail!("非法 Emby ItemId");
    }
    let client = EmbyClient::from_server(dispatcher, srv);
    let path = format!("/emby/Items/{}/Images/Primary", item_id);
    let mut resp = client
        .get(
            &path,
            &[("maxWidth", "340"), ("quality", "85")],
            Some(Duration::from_secs(10)),
        )
        .await?;
    if !resp.status().is_success() {
        bail!("Emby 海报拉取失败 HTTP {}", resp.status());
    }

    let mut ctype_headers = resp.headers().get_all(reqwest::header::CONTENT_TYPE).iter();
    let first_ctype = ctype_headers.next();
    if ctype_headers.next().is_some() {
        bail!("Emby 海报返回多个 Content-Type 响应头");
    }
    let ctype = validate_poster_content_type(first_ctype.and_then(|v| v.to_str().ok()))?;

    if let Some(content_len) = resp.content_length() {
        if content_len > MAX_EMBY_POSTER_BYTES as u64 {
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
    while let Some(chunk) = resp.chunk().await.map_err(|e| e.without_url())? {
        if bytes.len().saturating_add(chunk.len()) > MAX_EMBY_POSTER_BYTES {
            bail!(
                "Emby 海报响应体超过大小限制 ({} bytes)",
                MAX_EMBY_POSTER_BYTES
            );
        }
        bytes.extend_from_slice(&chunk);
    }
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
