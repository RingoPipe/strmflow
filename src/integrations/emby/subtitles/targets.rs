use crate::models::EmbyServerConfig;
use std::collections::HashSet;
use std::time::Duration;

use super::super::super::mapping::{apply_prefix_rules, reverse_apply_prefix_rules_with_score};
use super::super::client::EmbyClient;
use super::matching::{find_paired_strm_paths_for_subtitle, is_external_subtitle_path};

#[derive(Debug, Clone)]
pub(in crate::integrations::emby) struct EmbyVideoTarget {
    pub(super) id: String,
    pub(super) has_media_streams: bool,
    pub(super) ext_sub_paths: HashSet<String>,
}

pub(in crate::integrations::emby) fn parse_emby_video_target(
    it: &serde_json::Value,
) -> Option<EmbyVideoTarget> {
    let id = it
        .get("Id")
        .and_then(|v| v.as_str())
        .map(str::trim)
        .filter(|s| !s.is_empty())?
        .to_string();
    let streams = it
        .get("MediaSources")
        .and_then(|v| v.as_array())
        .and_then(|arr| arr.first())
        .and_then(|ms| ms.get("MediaStreams"))
        .and_then(|v| v.as_array());
    let mut has_media_streams = false;
    let mut ext_sub_paths = HashSet::new();
    if let Some(arr) = streams {
        for s in arr {
            let stype = s.get("Type").and_then(|v| v.as_str()).unwrap_or_default();
            if stype.eq_ignore_ascii_case("Video") || stype.eq_ignore_ascii_case("Audio") {
                has_media_streams = true;
            }
            if stype.eq_ignore_ascii_case("Subtitle")
                && s.get("IsExternal")
                    .and_then(|v| v.as_bool())
                    .unwrap_or(false)
            {
                if let Some(p) = s.get("Path").and_then(|v| v.as_str()) {
                    ext_sub_paths.insert(p.replace('\\', "/"));
                }
            }
        }
    }
    Some(EmbyVideoTarget {
        id,
        has_media_streams,
        ext_sub_paths,
    })
}

pub(super) async fn query_emby_items_by_path(
    client: &EmbyClient<'_>,
    emby_path: &str,
) -> Vec<serde_json::Value> {
    client
        .get_json_opt::<serde_json::Value>(
            "/emby/Items",
            &[
                ("Recursive", "true"),
                ("Path", emby_path),
                ("Fields", "Path,MediaSources"),
            ],
            Duration::from_secs(15),
        )
        .await
        .and_then(|v| v.get("Items").and_then(|x| x.as_array()).cloned())
        .unwrap_or_default()
}

pub(in crate::integrations::emby) async fn resolve_video_targets_for_emby_path(
    client: &EmbyClient<'_>,
    srv: &EmbyServerConfig,
    raw_target_path: &str,
    mapped_emby_path: &str,
) -> Vec<EmbyVideoTarget> {
    let mut query_paths = Vec::new();
    if is_external_subtitle_path(raw_target_path) {
        let raw_owned = raw_target_path.to_string();
        let mut reverse_candidates = Vec::new();
        for candidate in [raw_target_path, mapped_emby_path] {
            if let Some((_, reversed)) =
                reverse_apply_prefix_rules_with_score(candidate, &srv.path_mappings)
            {
                if reversed != raw_target_path && !reverse_candidates.contains(&reversed) {
                    reverse_candidates.push(reversed);
                }
            }
        }
        let paired_local = tokio::task::spawn_blocking(move || {
            let mut paired = find_paired_strm_paths_for_subtitle(&raw_owned);
            if paired.is_empty() {
                for local_sub in reverse_candidates {
                    paired = find_paired_strm_paths_for_subtitle(&local_sub);
                    if !paired.is_empty() {
                        break;
                    }
                }
            }
            paired
        })
        .await
        .unwrap_or_default();
        for p in paired_local {
            query_paths.push(apply_prefix_rules(&p, &srv.path_mappings));
        }
    }
    if query_paths.is_empty() {
        query_paths.push(mapped_emby_path.to_string());
    }

    let mut targets = Vec::new();
    let mut seen_ids = HashSet::new();
    for qp in query_paths {
        let items = query_emby_items_by_path(client, &qp).await;
        for it in items {
            let item_type = it.get("Type").and_then(|v| v.as_str()).unwrap_or_default();
            let is_video = matches!(item_type, "Episode" | "Movie" | "Video" | "MusicVideo");
            if is_video {
                if let Some(t) = parse_emby_video_target(&it) {
                    if seen_ids.insert(t.id.clone()) {
                        targets.push(t);
                    }
                }
            } else if let Some(parent_id) = it.get("Id").and_then(|v| v.as_str()) {
                let children = client
                    .get_json_opt::<serde_json::Value>(
                        "/emby/Items",
                        &[
                            ("ParentId", parent_id),
                            ("IncludeItemTypes", "Episode,Movie,Video"),
                            ("Recursive", "true"),
                            ("Fields", "Path,MediaSources"),
                        ],
                        Duration::from_secs(20),
                    )
                    .await
                    .and_then(|v| v.get("Items").and_then(|x| x.as_array()).cloned())
                    .unwrap_or_default();
                for child in children {
                    if let Some(t) = parse_emby_video_target(&child) {
                        if seen_ids.insert(t.id.clone()) {
                            targets.push(t);
                        }
                    }
                }
            }
        }
    }
    targets
}
