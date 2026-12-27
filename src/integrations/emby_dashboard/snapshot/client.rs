use super::super::formatting::parse_virtual_folders;
use super::mapping::{build_poster_item, dedup_poster_wall_items};
use super::types::SingleServerSnapshot;
use crate::integrations::emby::EmbyClient;
use crate::integrations::http::normalize_base_url;
use crate::integrations::IntegrationDispatcher;
use crate::models::{EmbyLibrarySummary, EmbyServerConfig};
use std::time::Duration;

const MAX_SNAPSHOT_ITEMS_PER_SERVER: usize = 500;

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

pub(super) async fn fetch_single_server_snapshot(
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
        for it in arr.iter().take(MAX_SNAPSHOT_ITEMS_PER_SERVER) {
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
