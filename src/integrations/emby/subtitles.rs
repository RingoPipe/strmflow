use crate::models::EmbyServerConfig;
use anyhow::{bail, Result};
use futures::stream::{self, StreamExt};
use serde_json::json;
use std::collections::HashSet;
use std::time::Duration;

use super::super::http::{
    drain_and_discard, outcome_for_body_error, read_bounded_json, IntegrationOutcome,
    MAX_DRAIN_BYTES, MAX_JSON_RESPONSE_BYTES,
};
use super::super::mapping::{apply_prefix_rules, reverse_apply_prefix_rules_with_score};
use super::super::IntegrationDispatcher;
use super::client::{EmbyClient, EMBY_SYNC_MEDIA_INFO_TIMEOUT};
use super::refresh::MAX_CONCURRENT_EMBY_ITEM_REFRESHES;

const EXTERNAL_SUBTITLE_EXTS: &[&str] = &["ass", "srt", "ssa", "sup", "vtt", "sub", "idx"];
const MAX_DEFERRED_SUBTITLE_RECHECK_ITEMS: usize = 64;
const DEFERRED_SUBTITLE_RECHECK_DELAY: Duration = Duration::from_secs(30);

pub(crate) fn is_external_subtitle_path(path: &str) -> bool {
    let Some(ext) = std::path::Path::new(path)
        .extension()
        .and_then(|e| e.to_str())
    else {
        return false;
    };
    EXTERNAL_SUBTITLE_EXTS
        .iter()
        .any(|allowed| ext.eq_ignore_ascii_case(allowed))
}

pub(crate) fn find_paired_strm_paths_for_subtitle(sub_path: &str) -> Vec<String> {
    let p = std::path::Path::new(sub_path);
    let Some(parent) = p.parent() else {
        return Vec::new();
    };
    let Some(sub_stem) = p.file_stem().and_then(|s| s.to_str()) else {
        return Vec::new();
    };
    let sub_stem_lower = sub_stem.to_lowercase();
    let Ok(entries) = std::fs::read_dir(parent) else {
        return Vec::new();
    };
    let mut matched = Vec::new();
    for entry in entries.flatten() {
        let ep = entry.path();
        if !ep
            .extension()
            .and_then(|e| e.to_str())
            .is_some_and(|e| e.eq_ignore_ascii_case("strm"))
        {
            continue;
        }
        let Some(strm_stem) = ep.file_stem().and_then(|s| s.to_str()) else {
            continue;
        };
        let strm_stem_lower = strm_stem.to_lowercase();
        if sub_stem_lower == strm_stem_lower
            || sub_stem_lower
                .strip_prefix(&strm_stem_lower)
                .is_some_and(|rest| rest.starts_with('.'))
        {
            matched.push(ep.to_string_lossy().replace('\\', "/"));
        }
    }
    matched.sort();
    matched.dedup();
    matched
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum StrmAssistantSyncOutcome {
    UpdatedSubtitles,
    ExtractedMediaInfo,
    SkippedNoMediaInfo,
    Unsupported404,
}

#[derive(Debug, Clone)]
pub(super) struct EmbyVideoTarget {
    id: String,
    has_media_streams: bool,
    ext_sub_paths: HashSet<String>,
}

fn parse_emby_video_target(it: &serde_json::Value) -> Option<EmbyVideoTarget> {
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

pub(super) async fn sync_single_item_via_strm_assistant(
    client: &EmbyClient<'_>,
    item_id: &str,
    has_media_streams: bool,
    extract_missing_media_info: bool,
) -> Result<StrmAssistantSyncOutcome> {
    if !has_media_streams {
        if !extract_missing_media_info {
            return Ok(StrmAssistantSyncOutcome::SkippedNoMediaInfo);
        }
        let (resp, pending) = client
            .post_json_with_query(
                "/emby/Items/SyncMediaInfo",
                &[("Id", item_id)],
                &json!([]),
                EMBY_SYNC_MEDIA_INFO_TIMEOUT,
            )
            .await?;
        let status = resp.status();
        drain_and_discard(resp, MAX_DRAIN_BYTES).await;
        if status == reqwest::StatusCode::NOT_FOUND {
            return Ok(StrmAssistantSyncOutcome::Unsupported404);
        }
        if !status.is_success() {
            bail!("SyncMediaInfo 提取失败 HTTP {}", status.as_u16());
        }
        if let Some(m) = pending {
            m.record(IntegrationOutcome::Success);
        }
        return Ok(StrmAssistantSyncOutcome::ExtractedMediaInfo);
    }

    let (read_resp, mut read_pending) = client
        .post_json_with_query(
            "/emby/Items/SyncMediaInfo",
            &[("Id", item_id)],
            &json!([]),
            EMBY_SYNC_MEDIA_INFO_TIMEOUT,
        )
        .await?;
    let read_status = read_resp.status();
    if read_status == reqwest::StatusCode::NOT_FOUND {
        drain_and_discard(read_resp, MAX_DRAIN_BYTES).await;
        return Ok(StrmAssistantSyncOutcome::Unsupported404);
    }
    if !read_status.is_success() {
        drain_and_discard(read_resp, MAX_DRAIN_BYTES).await;
        bail!("SyncMediaInfo 读取失败 HTTP {}", read_status.as_u16());
    }
    let bundles: serde_json::Value =
        match read_bounded_json(read_resp, MAX_JSON_RESPONSE_BYTES).await {
            Ok(val) => {
                if let Some(m) = read_pending.take() {
                    m.record(IntegrationOutcome::Success);
                }
                val
            }
            Err(err) => {
                if let Some(m) = read_pending.take() {
                    m.record(outcome_for_body_error(&err));
                }
                return Err(err);
            }
        };
    if !bundles.as_array().is_some_and(|arr| !arr.is_empty()) {
        return Ok(StrmAssistantSyncOutcome::SkippedNoMediaInfo);
    }

    let (write_resp, write_pending) = client
        .post_json_with_query(
            "/emby/Items/SyncMediaInfo",
            &[("Id", item_id)],
            &bundles,
            EMBY_SYNC_MEDIA_INFO_TIMEOUT,
        )
        .await?;
    let write_status = write_resp.status();
    drain_and_discard(write_resp, MAX_DRAIN_BYTES).await;
    if write_status == reqwest::StatusCode::NOT_FOUND {
        return Ok(StrmAssistantSyncOutcome::Unsupported404);
    }
    if !write_status.is_success() {
        bail!(
            "SyncMediaInfo 回写外挂字幕失败 HTTP {}",
            write_status.as_u16()
        );
    }
    if let Some(m) = write_pending {
        m.record(IntegrationOutcome::Success);
    }
    Ok(StrmAssistantSyncOutcome::UpdatedSubtitles)
}

async fn query_emby_items_by_path(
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

pub(super) async fn resolve_video_targets_for_emby_path(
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

#[derive(Debug, Default)]
pub(super) struct SubtitleBatchSummary {
    pub(super) updated: usize,
    pub(super) extracted: usize,
    pub(super) skipped_no_media: usize,
    pub(super) errors: usize,
    pub(super) unsupported_404: bool,
}

pub(super) async fn run_strm_assistant_subtitle_batch(
    client: &EmbyClient<'_>,
    targets: Vec<EmbyVideoTarget>,
    extract_missing_media_info: bool,
) -> SubtitleBatchSummary {
    let mut summary = SubtitleBatchSummary::default();
    let results: Vec<Result<StrmAssistantSyncOutcome>> = stream::iter(targets)
        .map(|t| async move {
            sync_single_item_via_strm_assistant(
                client,
                &t.id,
                t.has_media_streams,
                extract_missing_media_info,
            )
            .await
        })
        .buffered(MAX_CONCURRENT_EMBY_ITEM_REFRESHES)
        .collect()
        .await;

    for r in results {
        match r {
            Ok(StrmAssistantSyncOutcome::UpdatedSubtitles) => summary.updated += 1,
            Ok(StrmAssistantSyncOutcome::ExtractedMediaInfo) => summary.extracted += 1,
            Ok(StrmAssistantSyncOutcome::SkippedNoMediaInfo) => summary.skipped_no_media += 1,
            Ok(StrmAssistantSyncOutcome::Unsupported404) => summary.unsupported_404 = true,
            Err(_) => summary.errors += 1,
        }
    }
    summary
}

pub(super) async fn sync_external_subtitles_for_events(
    dispatcher: &IntegrationDispatcher,
    srv: &EmbyServerConfig,
    subtitle_events: &[(String, bool)],
) -> Option<String> {
    let raw_events = subtitle_events.to_vec();
    let mapped_pairs: Vec<(String, String, bool)> = tokio::task::spawn_blocking(move || {
        let mut out = Vec::new();
        for (sub_path, is_delete) in raw_events {
            for strm_path in find_paired_strm_paths_for_subtitle(&sub_path) {
                out.push((strm_path, sub_path.clone(), is_delete));
            }
        }
        out
    })
    .await
    .unwrap_or_default();

    if mapped_pairs.is_empty() {
        return None;
    }

    let mut strm_to_subs: std::collections::HashMap<String, Vec<(String, bool)>> =
        std::collections::HashMap::new();
    for (local_strm, local_sub, is_delete) in mapped_pairs {
        let emby_strm = apply_prefix_rules(&local_strm, &srv.path_mappings);
        let emby_sub = apply_prefix_rules(&local_sub, &srv.path_mappings).replace('\\', "/");
        strm_to_subs
            .entry(emby_strm)
            .or_default()
            .push((emby_sub, is_delete));
    }

    let client = EmbyClient::from_server(dispatcher, srv);
    let mut ready_targets = Vec::new();
    let mut seen_ids = HashSet::new();
    let mut deferred_recheck: Vec<(String, Vec<(String, bool)>)> = Vec::new();

    for (emby_strm, sub_expectations) in strm_to_subs {
        let items = query_emby_items_by_path(&client, &emby_strm).await;
        let mut matched_any = false;
        for it in items {
            if let Some(target) = parse_emby_video_target(&it) {
                matched_any = true;
                if target.has_media_streams {
                    if seen_ids.insert(target.id.clone()) {
                        ready_targets.push(target);
                    }
                } else if deferred_recheck.len() < MAX_DEFERRED_SUBTITLE_RECHECK_ITEMS {
                    deferred_recheck.push((emby_strm.clone(), sub_expectations.clone()));
                }
            }
        }
        if !matched_any && deferred_recheck.len() < MAX_DEFERRED_SUBTITLE_RECHECK_ITEMS {
            deferred_recheck.push((emby_strm, sub_expectations));
        }
    }

    let summary = if ready_targets.is_empty() {
        SubtitleBatchSummary::default()
    } else {
        run_strm_assistant_subtitle_batch(&client, ready_targets, false).await
    };

    if !deferred_recheck.is_empty() && !summary.unsupported_404 {
        spawn_deferred_subtitle_recheck(
            dispatcher,
            srv.clone(),
            deferred_recheck,
            DEFERRED_SUBTITLE_RECHECK_DELAY,
        );
    }

    if summary.unsupported_404 {
        return Some(format!(
            "Emby [{}] 未检测到神医 SyncMediaInfo 接口 (404)，已跳过外挂字幕单集同步",
            srv.name
        ));
    }
    if summary.updated == 0 && summary.skipped_no_media == 0 && summary.errors == 0 {
        return None;
    }
    Some(format!(
        "Emby [{}] 神医外挂字幕单集同步：更新 {} 条{}",
        srv.name,
        summary.updated,
        if summary.errors > 0 {
            format!("，失败 {} 条", summary.errors)
        } else {
            String::new()
        }
    ))
}

pub(in crate::integrations) fn spawn_deferred_subtitle_recheck(
    dispatcher: &IntegrationDispatcher,
    srv: EmbyServerConfig,
    deferred_recheck: Vec<(String, Vec<(String, bool)>)>,
    delay: Duration,
) -> bool {
    let mut shutdown_rx = dispatcher.shutdown_rx();
    if *shutdown_rx.borrow() || dispatcher.is_notify_closed() {
        return false;
    }
    let dispatcher_bg = dispatcher.detached_for_delivery();
    dispatcher.spawn_deferred_subtitle_task(async move {
        tokio::select! {
            _ = tokio::time::sleep(delay) => {}
            _ = crate::job_control::wait_for_shutdown(&mut shutdown_rx) => {
                return;
            }
        }
        if *shutdown_rx.borrow() {
            return;
        }
        let bg_client = EmbyClient::from_server(&dispatcher_bg, &srv);
        for (emby_strm, sub_expectations) in deferred_recheck {
            if *shutdown_rx.borrow() {
                return;
            }
            let items = query_emby_items_by_path(&bg_client, &emby_strm).await;
            for it in items {
                if *shutdown_rx.borrow() {
                    return;
                }
                let Some(target) = parse_emby_video_target(&it) else {
                    continue;
                };
                if !target.has_media_streams {
                    continue;
                }
                let needs_sync = sub_expectations.iter().any(|(sub_p, is_del)| {
                    if *is_del {
                        target.ext_sub_paths.contains(sub_p)
                    } else {
                        !target.ext_sub_paths.contains(sub_p)
                    }
                });
                if needs_sync {
                    let _ =
                        sync_single_item_via_strm_assistant(&bg_client, &target.id, true, false)
                            .await;
                }
            }
        }
    })
}
