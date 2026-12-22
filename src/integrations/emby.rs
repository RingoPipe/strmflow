pub use crate::models::EmbyLibraryBrief;
use crate::models::{
    parse_media_specs, parse_media_specs_with_templates, DownstreamChangeEvent, EmbyServerConfig,
    MoviePilotConfig, ParsedMediaSpecs,
};
use crate::outbound::truncate_body_for_log;
use crate::path_utils::parent_slash_path;
use anyhow::{bail, Result};
use chrono::Local;
use futures::stream::{self, StreamExt};
use regex::Regex;
use serde::{Deserialize, Serialize};
use serde_json::json;
use std::collections::HashSet;
use std::sync::{Arc, OnceLock};
use std::time::{Duration, Instant};

use super::emby_dashboard::{
    fetch_cached_image_url, fetch_cached_image_url_unlocked, get_poster_fetch_lock,
    parse_virtual_folders, proxy_emby_image_variant, MAX_EMBY_POSTER_BYTES,
};
use super::events::{optimize_deep_refresh_paths, optimize_downstream_events};
use super::http::{
    drain_and_discard, join_url, normalize_base_url, outcome_for_body_error, read_bounded_json,
    read_bounded_text, send_measured_deferred, validate_target_url, IntegrationOutcome,
    IntegrationTarget, PendingMeasurement, MAX_CONTROL_RESPONSE_BYTES, MAX_DRAIN_BYTES,
    MAX_JSON_RESPONSE_BYTES,
};
use super::mapping::{apply_prefix_rules, reverse_apply_prefix_rules_with_score};
use super::notifications::EmbyMediaNotifyCard;
use super::IntegrationDispatcher;

pub(super) const MAX_CONCURRENT_EMBY_SERVERS: usize = 8;
const MAX_CONCURRENT_EMBY_DEEP_REFRESHES: usize = 4;
const MAX_CONCURRENT_EMBY_ITEM_REFRESHES: usize = 4;
const MAX_DEFERRED_SUBTITLE_RECHECK_ITEMS: usize = 64;
const DEFERRED_SUBTITLE_RECHECK_DELAY: Duration = Duration::from_secs(30);
const EMBY_LIBRARY_FOLDERS_CACHE_MAX_ENTRIES: usize = 64;
const EMBY_LIBRARY_FOLDERS_CACHE_TTL: Duration = Duration::from_secs(60);
const DEFAULT_LOCAL_COVER_TIMEOUT: Duration = Duration::from_secs(2);
const EMBY_POST_TIMEOUT: Duration = Duration::from_secs(20);
const EMBY_ITEMS_QUERY_TIMEOUT: Duration = Duration::from_secs(20);
const EMBY_SYNC_MEDIA_INFO_TIMEOUT: Duration = Duration::from_secs(30);

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub(super) struct EmbyLibraryFoldersKey {
    pub(super) server_id: String,
    pub(super) base_host: String,
}

#[derive(Debug, Clone)]
pub(super) struct CachedEmbyLibraryFolders {
    pub(super) selectable: Option<Vec<(String, String)>>,
    pub(super) virtual_folders: Option<Vec<(String, String)>>,
    pub(super) cached_at: Instant,
}

const EXTERNAL_SUBTITLE_EXTS: &[&str] = &["ass", "srt", "ssa", "sup", "vtt", "sub", "idx"];

#[derive(Debug, Clone, Copy, Default)]
pub struct EmbyManualRefreshOptions {
    pub replace_all_metadata: bool,
    pub replace_all_images: bool,
    pub sync_external_subtitles: bool,
    pub extract_missing_media_info: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct EmbyTestResult {
    pub server_name: String,
    pub version: String,
    pub operating_system: String,
    pub libraries: Vec<EmbyLibraryBrief>,
}

pub(super) struct EmbyClient<'a> {
    dispatcher: &'a IntegrationDispatcher,
    server_id: &'a str,
    base: &'a str,
    api_key: &'a str,
}

impl<'a> EmbyClient<'a> {
    pub(super) fn from_server(
        dispatcher: &'a IntegrationDispatcher,
        srv: &'a EmbyServerConfig,
    ) -> Self {
        Self {
            dispatcher,
            server_id: srv.id.trim(),
            base: normalize_base_url(&srv.host),
            api_key: srv.api_key.trim(),
        }
    }

    pub(super) fn base(&self) -> &'a str {
        self.base
    }

    pub(super) fn validated_url(&self, path: &str) -> Result<String> {
        let url = join_url(self.base, path);
        validate_target_url(self.dispatcher, IntegrationTarget::Emby, &url)?;
        Ok(url)
    }

    pub(super) async fn get(
        &self,
        path: &str,
        extra_query: &[(&str, &str)],
        timeout: Option<Duration>,
    ) -> Result<(reqwest::Response, Option<PendingMeasurement>)> {
        let url = self.validated_url(path)?;
        let mut req = self
            .dispatcher
            .lan_client
            .get(&url)
            .query(&[("api_key", self.api_key)]);
        if !extra_query.is_empty() {
            req = req.query(extra_query);
        }
        if let Some(t) = timeout {
            req = req.timeout(t);
        }
        Ok(send_measured_deferred(IntegrationTarget::Emby, req)
            .await
            .map_err(|e| e.without_url())?)
    }

    pub(super) async fn get_json_opt<T: serde::de::DeserializeOwned>(
        &self,
        path: &str,
        extra_query: &[(&str, &str)],
        timeout: Duration,
    ) -> Option<T> {
        let (resp, mut pending_metric) = self.get(path, extra_query, Some(timeout)).await.ok()?;
        if !resp.status().is_success() {
            drain_and_discard(resp, MAX_DRAIN_BYTES).await;
            return None;
        }
        match read_bounded_json(resp, MAX_JSON_RESPONSE_BYTES).await {
            Ok(val) => {
                if let Some(m) = pending_metric.take() {
                    m.record(IntegrationOutcome::Success);
                }
                Some(val)
            }
            Err(err) => {
                if let Some(m) = pending_metric.take() {
                    m.record(outcome_for_body_error(&err));
                }
                tracing::warn!(
                    server_id = %self.server_id,
                    path = %path,
                    error = %err,
                    "Emby JSON response read or parse failed"
                );
                None
            }
        }
    }

    pub(super) async fn post_json(
        &self,
        path: &str,
        body: &serde_json::Value,
        timeout: Duration,
    ) -> Result<(reqwest::Response, Option<PendingMeasurement>)> {
        self.post_json_with_query(path, &[], body, timeout).await
    }

    pub(super) async fn post_json_with_query(
        &self,
        path: &str,
        extra_query: &[(&str, &str)],
        body: &serde_json::Value,
        timeout: Duration,
    ) -> Result<(reqwest::Response, Option<PendingMeasurement>)> {
        let url = self.validated_url(path)?;
        let mut req = self
            .dispatcher
            .lan_client
            .post(&url)
            .timeout(timeout)
            .query(&[("api_key", self.api_key)]);
        if !extra_query.is_empty() {
            req = req.query(extra_query);
        }
        req = req.json(body);
        Ok(send_measured_deferred(IntegrationTarget::Emby, req)
            .await
            .map_err(|e| e.without_url())?)
    }

    pub(super) async fn post_empty(
        &self,
        path: &str,
        extra_query: &[(&str, &str)],
        timeout: Duration,
    ) -> Result<(reqwest::Response, Option<PendingMeasurement>)> {
        let url = self.validated_url(path)?;
        let mut req = self
            .dispatcher
            .lan_client
            .post(&url)
            .timeout(timeout)
            .query(&[("api_key", self.api_key)]);
        if !extra_query.is_empty() {
            req = req.query(extra_query);
        }
        Ok(send_measured_deferred(IntegrationTarget::Emby, req)
            .await
            .map_err(|e| e.without_url())?)
    }
}

pub(super) async fn test_emby_server(
    dispatcher: &IntegrationDispatcher,
    srv: &EmbyServerConfig,
) -> Result<EmbyTestResult> {
    let client = EmbyClient::from_server(dispatcher, srv);
    if client.base.is_empty() || client.api_key.is_empty() {
        bail!("请先填写 Emby 地址与 API Key");
    }
    let (info_resp, mut info_pending) = client
        .get("/emby/System/Info", &[], Some(Duration::from_secs(15)))
        .await?;
    let info_status = info_resp.status();
    if !info_status.is_success() {
        let txt = read_bounded_text(info_resp, MAX_CONTROL_RESPONSE_BYTES)
            .await
            .unwrap_or_default();
        tracing::warn!(
            server_name = %srv.name,
            status = info_status.as_u16(),
            body_snippet = %truncate_body_for_log(&txt, 256),
            "Emby System/Info test returned non-success status"
        );
        bail!("连接 Emby 失败 (HTTP {})", info_status.as_u16());
    }
    let info: serde_json::Value = match read_bounded_json(info_resp, MAX_JSON_RESPONSE_BYTES).await
    {
        Ok(val) => {
            if let Some(m) = info_pending.take() {
                m.record(IntegrationOutcome::Success);
            }
            val
        }
        Err(err) => {
            if let Some(m) = info_pending.take() {
                m.record(outcome_for_body_error(&err));
            }
            return Err(err);
        }
    };
    let server_name = info
        .get("ServerName")
        .and_then(|v| v.as_str())
        .unwrap_or("Emby")
        .to_string();
    let version = info
        .get("Version")
        .and_then(|v| v.as_str())
        .unwrap_or_default()
        .to_string();
    let operating_system = info
        .get("OperatingSystemDisplayName")
        .or_else(|| info.get("OperatingSystem"))
        .and_then(|v| v.as_str())
        .unwrap_or_default()
        .to_string();

    let libraries = match client
        .get(
            "/emby/Library/VirtualFolders",
            &[],
            Some(Duration::from_secs(15)),
        )
        .await
    {
        Ok((vf_resp, mut vf_pending)) if vf_resp.status().is_success() => {
            match read_bounded_json::<Vec<serde_json::Value>>(vf_resp, MAX_JSON_RESPONSE_BYTES)
                .await
            {
                Ok(arr) => {
                    if let Some(m) = vf_pending.take() {
                        m.record(IntegrationOutcome::Success);
                    }
                    parse_virtual_folders(arr).0
                }
                Err(err) => {
                    if let Some(m) = vf_pending.take() {
                        m.record(outcome_for_body_error(&err));
                    }
                    Vec::new()
                }
            }
        }
        Ok((vf_resp, _)) => {
            drain_and_discard(vf_resp, MAX_DRAIN_BYTES).await;
            Vec::new()
        }
        Err(_) => Vec::new(),
    };

    Ok(EmbyTestResult {
        server_name,
        version,
        operating_system,
        libraries,
    })
}

struct ServerChangeJob {
    srv: EmbyServerConfig,
    updates: Vec<serde_json::Value>,
    optimized_deep: Vec<String>,
    subtitle_events: Vec<(String, bool)>,
}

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

fn build_server_change_job(
    srv: &EmbyServerConfig,
    optimized: &[DownstreamChangeEvent],
    raw_events: &[DownstreamChangeEvent],
    protected_roots: &[String],
) -> Option<ServerChangeJob> {
    let mut updates = Vec::new();
    let mut deep_refresh_paths = HashSet::new();
    let mapped_protected: Vec<String> = protected_roots
        .iter()
        .map(|r| apply_prefix_rules(r, &srv.path_mappings))
        .collect();

    for ev in optimized {
        let allow = match ev.media_kind.as_str() {
            "strm" | "folder" => {
                if ev.action == "wash_upgrade" {
                    srv.refresh_on_wash
                } else {
                    srv.refresh_on_strm
                }
            }
            "metadata" => srv.refresh_on_metadata,
            _ => true,
        };
        if !allow {
            continue;
        }
        let mapped_path = apply_prefix_rules(&ev.local_path, &srv.path_mappings);
        let update_type = match ev.action.as_str() {
            "delete" => "Deleted",
            "create" => "Created",
            _ => "Modified",
        };
        updates.push(json!({ "Path": mapped_path, "UpdateType": update_type }));

        if ev.action == "update_meta" || ev.action == "wash_upgrade" {
            let target = if ev.media_kind == "metadata" {
                parent_slash_path(&mapped_path)
            } else {
                mapped_path
            };
            deep_refresh_paths.insert(target);
        }
    }

    let mut subtitle_events = Vec::new();
    if srv.sync_subtitles_via_strm_assistant {
        let mut seen = HashSet::new();
        for ev in raw_events {
            if is_external_subtitle_path(&ev.local_path) {
                let is_delete = ev.action == "delete";
                if seen.insert((ev.local_path.clone(), is_delete)) {
                    subtitle_events.push((ev.local_path.clone(), is_delete));
                }
            }
        }
    }

    let optimized_deep = optimize_deep_refresh_paths(&deep_refresh_paths, &mapped_protected);
    if updates.is_empty() && optimized_deep.is_empty() && subtitle_events.is_empty() {
        return None;
    }
    Some(ServerChangeJob {
        srv: srv.clone(),
        updates,
        optimized_deep,
        subtitle_events,
    })
}

pub(super) async fn notify_emby_changes(
    dispatcher: &IntegrationDispatcher,
    servers: &[EmbyServerConfig],
    events: &[DownstreamChangeEvent],
    protected_roots: &[String],
) -> Vec<String> {
    if events.is_empty() {
        return Vec::new();
    }
    let optimized = optimize_downstream_events(events, protected_roots);
    notify_emby_changes_preoptimized(dispatcher, servers, &optimized, events, protected_roots).await
}

pub(super) async fn notify_emby_changes_preoptimized(
    dispatcher: &IntegrationDispatcher,
    servers: &[EmbyServerConfig],
    optimized: &[DownstreamChangeEvent],
    raw_events: &[DownstreamChangeEvent],
    protected_roots: &[String],
) -> Vec<String> {
    let has_sub_targets = servers.iter().any(|s| {
        s.enabled
            && s.sync_subtitles_via_strm_assistant
            && !s.host.trim().is_empty()
            && !s.api_key.trim().is_empty()
    }) && raw_events
        .iter()
        .any(|e| is_external_subtitle_path(&e.local_path));
    if optimized.is_empty() && !has_sub_targets {
        return Vec::new();
    }

    let server_jobs: Vec<_> = servers
        .iter()
        .filter(|s| s.enabled && !s.host.trim().is_empty() && !s.api_key.trim().is_empty())
        .filter_map(|srv| build_server_change_job(srv, optimized, raw_events, protected_roots))
        .collect();
    let raw_event_count = raw_events.len();
    let mut per_server_logs: Vec<(usize, Vec<String>)> =
        stream::iter(server_jobs.into_iter().enumerate())
            .map(|(srv_idx, job)| async move {
                let ServerChangeJob {
                    srv,
                    updates,
                    optimized_deep,
                    subtitle_events,
                } = job;
                let mut srv_logs = Vec::new();
                if srv.time_delay > 0 {
                    tokio::time::sleep(Duration::from_secs(srv.time_delay.min(60))).await;
                }
                let client = EmbyClient::from_server(dispatcher, &srv);
                if !updates.is_empty() {
                    if let Err(e) = client.validated_url("/emby/Library/Media/Updated") {
                        srv_logs.push(format!("Emby [{}] URL 校验失败: {}", srv.name, e));
                        return (srv_idx, srv_logs);
                    }
                    match client
                        .post_json(
                            "/emby/Library/Media/Updated",
                            &json!({ "Updates": updates }),
                            EMBY_POST_TIMEOUT,
                        )
                        .await
                    {
                        Ok((r, pending)) if r.status().is_success() => {
                            drain_and_discard(r, MAX_DRAIN_BYTES).await;
                            if let Some(m) = pending {
                                m.record(IntegrationOutcome::Success);
                            }
                            srv_logs.push(format!(
                                "Emby [{}] 已通知扫库 ({} 条变更 / 原始 {} 条, 延迟 {}s)",
                                srv.name,
                                updates.len(),
                                raw_event_count,
                                srv.time_delay
                            ));
                        }
                        Ok((r, _)) => {
                            let status = r.status();
                            drain_and_discard(r, MAX_DRAIN_BYTES).await;
                            srv_logs.push(format!("Emby [{}] HTTP {}", srv.name, status));
                        }
                        Err(e) => srv_logs.push(format!("Emby [{}] 异常: {}", srv.name, e)),
                    }
                }
                if !optimized_deep.is_empty() {
                    let srv_ref = &srv;
                    let mut deep_logs: Vec<(usize, Option<String>)> =
                        stream::iter(optimized_deep.into_iter().enumerate())
                            .map(|(deep_idx, p)| async move {
                                let res = force_refresh_single_server(
                                    dispatcher,
                                    srv_ref,
                                    &p,
                                    &p,
                                    EmbyManualRefreshOptions {
                                        replace_all_metadata: false,
                                        replace_all_images: true,
                                        sync_external_subtitles: false,
                                        extract_missing_media_info: false,
                                    },
                                )
                                .await
                                .ok();
                                (deep_idx, res)
                            })
                            .buffer_unordered(MAX_CONCURRENT_EMBY_DEEP_REFRESHES)
                            .collect()
                            .await;
                    deep_logs.sort_by_key(|(idx, _)| *idx);
                    srv_logs.extend(deep_logs.into_iter().filter_map(|(_, msg)| msg));
                }
                if !subtitle_events.is_empty() {
                    if let Some(msg) =
                        sync_external_subtitles_for_events(dispatcher, &srv, &subtitle_events).await
                    {
                        srv_logs.push(msg);
                    }
                }
                (srv_idx, srv_logs)
            })
            .buffer_unordered(MAX_CONCURRENT_EMBY_SERVERS)
            .collect()
            .await;

    per_server_logs.sort_by_key(|(idx, _)| *idx);
    per_server_logs
        .into_iter()
        .flat_map(|(_, srv_logs)| srv_logs)
        .collect()
}

pub(super) async fn manual_force_refresh_emby(
    dispatcher: &IntegrationDispatcher,
    servers: &[EmbyServerConfig],
    server_id: Option<&str>,
    target_path: &str,
    replace_all_metadata: bool,
    replace_all_images: bool,
) -> Result<Vec<String>> {
    manual_force_refresh_emby_with_options(
        dispatcher,
        servers,
        server_id,
        target_path,
        EmbyManualRefreshOptions {
            replace_all_metadata,
            replace_all_images,
            sync_external_subtitles: false,
            extract_missing_media_info: false,
        },
    )
    .await
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct EmbyForceRefreshEntry {
    pub message: String,
    pub failed: bool,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct EmbyForceRefreshReport {
    pub entries: Vec<EmbyForceRefreshEntry>,
    pub failed_count: usize,
}

pub(super) async fn manual_force_refresh_emby_report(
    dispatcher: &IntegrationDispatcher,
    servers: &[EmbyServerConfig],
    server_id: Option<&str>,
    target_path: &str,
    opts: EmbyManualRefreshOptions,
) -> Result<EmbyForceRefreshReport> {
    let active: Vec<EmbyServerConfig> = servers
        .iter()
        .filter(|s| s.enabled && !s.host.trim().is_empty() && server_id.is_none_or(|id| id == s.id))
        .cloned()
        .collect();
    if active.is_empty() {
        bail!("未找到已启用的 Emby 服务器配置，请先在「Emby 媒体库插件」页启用并保存");
    }
    let outcomes: Vec<(String, Result<String>)> = stream::iter(active)
        .map(|srv| async move {
            let srv_name = srv.name.clone();
            let mapped = apply_prefix_rules(target_path, &srv.path_mappings);
            let res =
                force_refresh_single_server(dispatcher, &srv, target_path, &mapped, opts).await;
            (srv_name, res)
        })
        .buffered(MAX_CONCURRENT_EMBY_SERVERS)
        .collect()
        .await;
    let mut entries = Vec::with_capacity(outcomes.len());
    let mut errors = Vec::new();
    let mut succeeded = 0usize;
    for (srv_name, outcome) in outcomes {
        match outcome {
            Ok(message) => {
                succeeded += 1;
                entries.push(EmbyForceRefreshEntry {
                    message,
                    failed: false,
                });
            }
            Err(e) => {
                let err_msg = format!("Emby [{}] 刷新失败: {}", srv_name, e);
                errors.push(err_msg.clone());
                entries.push(EmbyForceRefreshEntry {
                    message: err_msg,
                    failed: true,
                });
            }
        }
    }
    if succeeded == 0 {
        bail!("{}", errors.join("；"));
    }
    Ok(EmbyForceRefreshReport {
        failed_count: errors.len(),
        entries,
    })
}

pub(super) async fn manual_force_refresh_emby_with_options(
    dispatcher: &IntegrationDispatcher,
    servers: &[EmbyServerConfig],
    server_id: Option<&str>,
    target_path: &str,
    opts: EmbyManualRefreshOptions,
) -> Result<Vec<String>> {
    let report =
        manual_force_refresh_emby_report(dispatcher, servers, server_id, target_path, opts).await?;
    Ok(report.entries.into_iter().map(|e| e.message).collect())
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum StrmAssistantSyncOutcome {
    UpdatedSubtitles,
    ExtractedMediaInfo,
    SkippedNoMediaInfo,
    Unsupported404,
}

#[derive(Debug, Clone)]
struct EmbyVideoTarget {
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

async fn sync_single_item_via_strm_assistant(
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

async fn resolve_video_targets_for_emby_path(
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
struct SubtitleBatchSummary {
    updated: usize,
    extracted: usize,
    skipped_no_media: usize,
    errors: usize,
    unsupported_404: bool,
}

async fn run_strm_assistant_subtitle_batch(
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

async fn sync_external_subtitles_for_events(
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

pub(super) fn spawn_deferred_subtitle_recheck(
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

async fn force_refresh_single_server(
    dispatcher: &IntegrationDispatcher,
    srv: &EmbyServerConfig,
    raw_target_path: &str,
    emby_path: &str,
    opts: EmbyManualRefreshOptions,
) -> Result<String> {
    let client = EmbyClient::from_server(dispatcher, srv);
    let run_native_refresh = opts.replace_all_metadata
        || opts.replace_all_images
        || (!opts.sync_external_subtitles && !opts.extract_missing_media_info);
    let mut parts: Vec<String> = Vec::new();

    if run_native_refresh {
        let (resp, mut pending) = client
            .get(
                "/emby/Items",
                &[
                    ("Recursive", "true"),
                    ("Path", emby_path),
                    ("Fields", "Path"),
                ],
                Some(EMBY_ITEMS_QUERY_TIMEOUT),
            )
            .await?;

        let mut native_done = false;
        if resp.status().is_success() {
            let item_ids: Vec<String> =
                match read_bounded_json::<serde_json::Value>(resp, MAX_JSON_RESPONSE_BYTES).await {
                    Ok(v) => {
                        if let Some(m) = pending.take() {
                            m.record(IntegrationOutcome::Success);
                        }
                        v.get("Items")
                            .and_then(|x| x.as_array())
                            .cloned()
                            .unwrap_or_default()
                            .into_iter()
                            .filter_map(|it| {
                                let raw = it.get("Id").and_then(|v| v.as_str())?;
                                let trimmed = raw.trim();
                                if is_valid_emby_item_id(trimmed) {
                                    Some(trimmed.to_string())
                                } else {
                                    tracing::debug!(
                                        item_id = %raw,
                                        "Skipping Emby item refresh for invalid item ID"
                                    );
                                    None
                                }
                            })
                            .collect()
                    }
                    Err(err) => {
                        if let Some(m) = pending.take() {
                            m.record(outcome_for_body_error(&err));
                        }
                        Vec::new()
                    }
                };
            if !item_ids.is_empty() {
                let client_ref = &client;
                let meta_flag = if opts.replace_all_metadata {
                    "true"
                } else {
                    "false"
                };
                let img_flag = if opts.replace_all_images {
                    "true"
                } else {
                    "false"
                };
                let outcomes: Vec<(String, Result<reqwest::StatusCode>)> = stream::iter(item_ids)
                    .map(|id| async move {
                        let path = format!("/emby/Items/{}/Refresh", id);
                        let res = client_ref
                            .post_empty(
                                &path,
                                &[
                                    ("Recursive", "true"),
                                    ("MetadataRefreshMode", "FullRefresh"),
                                    ("ImageRefreshMode", "FullRefresh"),
                                    ("ReplaceAllMetadata", meta_flag),
                                    ("ReplaceAllImages", img_flag),
                                ],
                                EMBY_POST_TIMEOUT,
                            )
                            .await;
                        match res {
                            Ok((r, refresh_pending)) => {
                                let status = r.status();
                                drain_and_discard(r, MAX_DRAIN_BYTES).await;
                                if status.is_success() {
                                    if let Some(m) = refresh_pending {
                                        m.record(IntegrationOutcome::Success);
                                    }
                                }
                                (id, Ok(status))
                            }
                            Err(e) => (id, Err(e)),
                        }
                    })
                    .buffered(MAX_CONCURRENT_EMBY_ITEM_REFRESHES)
                    .collect()
                    .await;
                let mut refreshed_ids = Vec::new();
                let mut failed_items = Vec::new();
                for (id, outcome) in outcomes {
                    match outcome {
                        Ok(status) if status.is_success() => refreshed_ids.push(id),
                        Ok(status) => {
                            failed_items.push(format!("{}(HTTP {})", id, status.as_u16()))
                        }
                        Err(e) => failed_items.push(format!("{}({})", id, e)),
                    }
                }
                if !refreshed_ids.is_empty() {
                    if failed_items.is_empty() {
                        parts.push(format!(
                            "Emby [{}] 深度刷新成功 ItemId=[{}] 路径='{}'",
                            srv.name,
                            refreshed_ids.join(","),
                            emby_path
                        ));
                    } else {
                        parts.push(format!(
                            "Emby [{}] 深度刷新部分成功 ItemId=[{}] 失败=[{}] 路径='{}'",
                            srv.name,
                            refreshed_ids.join(","),
                            failed_items.join(","),
                            emby_path
                        ));
                    }
                    native_done = true;
                } else if !failed_items.is_empty() {
                    bail!(
                        "Emby [{}] 深度刷新全部失败 [{}]",
                        srv.name,
                        failed_items.join(",")
                    );
                }
            }
        } else {
            drain_and_discard(resp, MAX_DRAIN_BYTES).await;
        }

        if !native_done {
            let (r, update_pending) = client
                .post_json(
                    "/emby/Library/Media/Updated",
                    &json!({ "Updates": [{ "Path": emby_path, "UpdateType": "Modified" }] }),
                    EMBY_POST_TIMEOUT,
                )
                .await?;
            let status = r.status();
            if !status.is_success() {
                let body = read_bounded_text(r, MAX_CONTROL_RESPONSE_BYTES)
                    .await
                    .unwrap_or_default();
                tracing::warn!(
                    server_name = %srv.name,
                    status = status.as_u16(),
                    body_snippet = %truncate_body_for_log(&body, 256),
                    "Emby /Library/Media/Updated returned non-success status"
                );
                bail!("Emby [{}] 刷新失败 (HTTP {})", srv.name, status.as_u16());
            }
            drain_and_discard(r, MAX_DRAIN_BYTES).await;
            if let Some(m) = update_pending {
                m.record(IntegrationOutcome::Success);
            }
            parts.push(format!(
                "Emby [{}] 已通过 /Library/Media/Updated 触发局部扫描 '{}'",
                srv.name, emby_path
            ));
        }
    }

    if opts.sync_external_subtitles || opts.extract_missing_media_info {
        let targets =
            resolve_video_targets_for_emby_path(&client, srv, raw_target_path, emby_path).await;
        if targets.is_empty() {
            parts.push(format!(
                "Emby [{}] 神医外挂字幕同步：路径 '{}' 下未匹配到已入库视频条目",
                srv.name, emby_path
            ));
        } else {
            let summary = run_strm_assistant_subtitle_batch(
                &client,
                targets,
                opts.extract_missing_media_info,
            )
            .await;
            if summary.unsupported_404 {
                parts.push(format!(
                    "Emby [{}] 未检测到神医 SyncMediaInfo 接口 (404)，请确认 Emby 已安装神医助手",
                    srv.name
                ));
            } else {
                let mut detail = format!("外挂字幕更新 {} 条", summary.updated);
                if summary.extracted > 0 {
                    detail.push_str(&format!("，补提缺失媒体信息 {} 条", summary.extracted));
                }
                if summary.skipped_no_media > 0 {
                    detail.push_str(&format!(
                        "，跳过尚无媒体信息 {} 条（防误触 ffprobe）",
                        summary.skipped_no_media
                    ));
                }
                if summary.errors > 0 {
                    detail.push_str(&format!("，失败 {} 条", summary.errors));
                }
                parts.push(format!("Emby [{}] 神医精准同步完成：{}", srv.name, detail));
            }
        }
    }

    Ok(parts.join("；"))
}

fn provider_id_ci(item: &serde_json::Value, wanted: &str) -> String {
    item.get("ProviderIds")
        .and_then(|v| v.as_object())
        .and_then(|map| {
            map.iter()
                .find(|(k, _)| k.eq_ignore_ascii_case(wanted))
                .and_then(|(_, v)| v.as_str())
        })
        .map(str::trim)
        .unwrap_or_default()
        .to_string()
}

#[derive(Debug, Clone, Default)]
pub(crate) struct SpecsConsensus {
    specs: ParsedMediaSpecs,
    resolution_conflict: bool,
    source_conflict: bool,
    video_codec_conflict: bool,
    hdr_range_conflict: bool,
    bit_depth_conflict: bool,
    audio_codec_conflict: bool,
    release_group_conflict: bool,
    language_conflict: bool,
}

impl SpecsConsensus {
    fn fold_field(slot: &mut String, conflict: &mut bool, incoming: &str) {
        let val = incoming.trim();
        if val.is_empty() || *conflict {
            return;
        }
        if slot.is_empty() {
            *slot = val.to_string();
        } else if !slot.eq_ignore_ascii_case(val) {
            slot.clear();
            *conflict = true;
        }
    }

    pub(crate) fn fold(&mut self, incoming: &ParsedMediaSpecs) {
        Self::fold_field(
            &mut self.specs.resolution,
            &mut self.resolution_conflict,
            &incoming.resolution,
        );
        Self::fold_field(
            &mut self.specs.source,
            &mut self.source_conflict,
            &incoming.source,
        );
        Self::fold_field(
            &mut self.specs.video_codec,
            &mut self.video_codec_conflict,
            &incoming.video_codec,
        );
        Self::fold_field(
            &mut self.specs.hdr_range,
            &mut self.hdr_range_conflict,
            &incoming.hdr_range,
        );
        Self::fold_field(
            &mut self.specs.bit_depth,
            &mut self.bit_depth_conflict,
            &incoming.bit_depth,
        );
        Self::fold_field(
            &mut self.specs.audio_codec,
            &mut self.audio_codec_conflict,
            &incoming.audio_codec,
        );
        Self::fold_field(
            &mut self.specs.release_group,
            &mut self.release_group_conflict,
            &incoming.release_group,
        );
        Self::fold_field(
            &mut self.specs.language,
            &mut self.language_conflict,
            &incoming.language,
        );
    }

    pub(crate) fn resolved_specs(&self) -> ParsedMediaSpecs {
        let mut out = self.specs.clone();
        self.apply_conflicts_to(&mut out);
        out
    }

    pub(crate) fn apply_conflicts_to(&self, specs: &mut ParsedMediaSpecs) {
        if self.resolution_conflict {
            specs.resolution.clear();
            specs.source.clear();
            specs.video_codec.clear();
            specs.hdr_range.clear();
            specs.bit_depth.clear();
            specs.audio_codec.clear();
        } else {
            if self.source_conflict {
                specs.source.clear();
            }
            if self.video_codec_conflict {
                specs.video_codec.clear();
            }
            if self.hdr_range_conflict {
                specs.hdr_range.clear();
            }
            if self.bit_depth_conflict {
                specs.bit_depth.clear();
            }
            if self.audio_codec_conflict {
                specs.audio_codec.clear();
            }
        }
        if self.release_group_conflict {
            specs.release_group.clear();
        }
        if self.language_conflict {
            specs.language.clear();
        }
    }

    pub(crate) fn has_resolution_conflict(&self) -> bool {
        self.resolution_conflict
    }

    pub(crate) fn has_release_group_conflict(&self) -> bool {
        self.release_group_conflict
    }

    pub(crate) fn has_any_conflict(&self) -> bool {
        self.resolution_conflict
            || self.source_conflict
            || self.video_codec_conflict
            || self.hdr_range_conflict
            || self.bit_depth_conflict
            || self.audio_codec_conflict
            || self.release_group_conflict
            || self.language_conflict
    }
}

pub(crate) fn specs_from_card(card: &EmbyMediaNotifyCard) -> ParsedMediaSpecs {
    ParsedMediaSpecs {
        resolution: card.resolution.clone(),
        source: card.media_source.clone(),
        video_codec: card.video_codec.clone(),
        hdr_range: card.hdr_range.clone(),
        bit_depth: card.bit_depth.clone(),
        audio_codec: card.audio_codec.clone(),
        release_group: card.release_group.clone(),
        language: card.language.clone(),
    }
}

pub(crate) fn apply_specs_to_card(card: &mut EmbyMediaNotifyCard, specs: ParsedMediaSpecs) {
    card.resolution = specs.resolution;
    card.media_source = specs.source;
    card.video_codec = specs.video_codec;
    card.hdr_range = specs.hdr_range;
    card.bit_depth = specs.bit_depth;
    card.audio_codec = specs.audio_codec;
    card.release_group = specs.release_group;
    card.language = specs.language;
}

struct GroupedEpisodeInfo {
    season: u32,
    episodes: Vec<u32>,
    label: String,
}

fn extract_grouped_episode_count(title: &str) -> Option<usize> {
    static COUNT_RE: OnceLock<Regex> = OnceLock::new();
    let re = COUNT_RE.get_or_init(|| {
        Regex::new(r"(?i)\b(\d{1,3})\s+new\s+episodes?\b").expect("valid episode count regex")
    });
    re.captures(title)
        .and_then(|caps| caps[1].parse::<usize>().ok())
        .filter(|&n| n > 0)
}

fn extract_grouped_episode_info(
    text: &str,
    expected_count: Option<usize>,
) -> Option<GroupedEpisodeInfo> {
    static EP_RE: OnceLock<Regex> = OnceLock::new();
    let re = EP_RE.get_or_init(|| {
        Regex::new(
            r"(?i)\bS(\d{1,2})\s*,?\s*(?:E|Ep\.?\s*)(\d{1,4})(?:\s*[-~]\s*(?:E|Ep\.?\s*)?(\d{1,4}))?\b",
        )
        .expect("valid episode regex")
    });
    let mut season: Option<u32> = None;
    let mut episodes = std::collections::BTreeSet::new();
    for caps in re.captures_iter(text) {
        let Ok(s) = caps[1].parse::<u32>() else {
            continue;
        };
        let Ok(e1) = caps[2].parse::<u32>() else {
            continue;
        };
        let e2 = caps
            .get(3)
            .and_then(|m| m.as_str().parse::<u32>().ok())
            .unwrap_or(e1);
        match season {
            None => season = Some(s),
            Some(prev) if prev != s => continue,
            Some(_) => {}
        }
        let hi = e2.max(e1).min(e1.saturating_add(100));
        for ep in e1..=hi {
            episodes.insert(ep);
        }
    }
    match season {
        Some(s) if !episodes.is_empty() => {
            // Emby grouped notifications can summarize a contiguous span by listing only the
            // boundary episodes while declaring the total count in the title (e.g. "8 new episodes").
            if let (Some(expected), Some(&lo), Some(&hi)) =
                (expected_count, episodes.first(), episodes.last())
            {
                let span = hi.saturating_sub(lo);
                if expected > episodes.len()
                    && span <= 100
                    && (span as usize).saturating_add(1) == expected
                {
                    for ep in lo..=hi {
                        episodes.insert(ep);
                    }
                }
            }
            let label = super::notify_queue::format_episode_set(s, &episodes);
            Some(GroupedEpisodeInfo {
                season: s,
                episodes: episodes.into_iter().collect(),
                label,
            })
        }
        _ => None,
    }
}

#[cfg(test)]
pub(crate) fn parse_emby_media_card_from_payload(
    payload: &serde_json::Value,
    public_link: &str,
    uploaded_image: Option<(Vec<u8>, &'static str)>,
) -> (EmbyMediaNotifyCard, String, String) {
    parse_emby_media_card_from_payload_with_mp(payload, public_link, uploaded_image, None)
}

pub(crate) fn parse_emby_media_card_from_payload_with_mp(
    payload: &serde_json::Value,
    public_link: &str,
    uploaded_image: Option<(Vec<u8>, &'static str)>,
    mp: Option<&MoviePilotConfig>,
) -> (EmbyMediaNotifyCard, String, String) {
    let item = payload.get("Item").unwrap_or(&serde_json::Value::Null);
    let item_type = item
        .get("Type")
        .and_then(|v| v.as_str())
        .unwrap_or_default();
    let media_kind = match item_type {
        "Movie" => "movie",
        "Episode" => "episode",
        "Series" | "Season" => "series",
        _ => "other",
    }
    .to_string();

    let item_name = item
        .get("Name")
        .and_then(|v| v.as_str())
        .map(str::trim)
        .unwrap_or_default();
    let series_name = item
        .get("SeriesName")
        .and_then(|v| v.as_str())
        .map(str::trim)
        .unwrap_or_default();
    let title = if (media_kind == "episode" || media_kind == "series") && !series_name.is_empty() {
        series_name.to_string()
    } else if !item_name.is_empty() {
        item_name.to_string()
    } else {
        payload
            .get("Title")
            .and_then(|v| v.as_str())
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .unwrap_or("未知媒体")
            .to_string()
    };

    let parent_idx = item
        .get("ParentIndexNumber")
        .and_then(|v| v.as_u64())
        .and_then(|n| u32::try_from(n).ok());
    let ep_idx = item
        .get("IndexNumber")
        .and_then(|v| v.as_u64())
        .and_then(|n| u32::try_from(n).ok());
    let ep_end = item
        .get("IndexNumberEnd")
        .and_then(|v| v.as_u64())
        .and_then(|n| u32::try_from(n).ok());

    let mut episode_label = if media_kind == "episode" {
        match (parent_idx, ep_idx, ep_end) {
            (Some(s), Some(lo), Some(hi)) if hi > lo => format!("S{:02} E{:02}-E{:02}", s, lo, hi),
            (Some(s), Some(ep), _) => format!("S{:02} E{:02}", s, ep),
            (None, Some(ep), _) => format!("E{:02}", ep),
            _ => String::new(),
        }
    } else if item_type == "Season" {
        ep_idx.map(|s| format!("S{:02}", s)).unwrap_or_default()
    } else {
        String::new()
    };

    let mut season_number = if item_type == "Season" {
        ep_idx.or(parent_idx)
    } else {
        parent_idx
    };
    let mut episode_numbers = Vec::new();
    if media_kind == "episode" {
        if let Some(lo) = ep_idx {
            let hi = ep_end.filter(|&e| e > lo).unwrap_or(lo);
            for ep in lo..=hi.min(lo.saturating_add(100)) {
                episode_numbers.push(ep);
            }
        }
    }

    if (episode_label.is_empty() || (item_type == "Season" && episode_numbers.is_empty()))
        && (media_kind == "episode" || media_kind == "series")
    {
        let desc = payload
            .get("Description")
            .and_then(|v| v.as_str())
            .unwrap_or_default();
        let webhook_title = payload
            .get("Title")
            .and_then(|v| v.as_str())
            .unwrap_or_default();
        let expected_count = extract_grouped_episode_count(webhook_title);
        if let Some(info) = extract_grouped_episode_info(desc, expected_count)
            .or_else(|| extract_grouped_episode_info(webhook_title, expected_count))
        {
            episode_label = info.label;
            if season_number.is_none() {
                season_number = Some(info.season);
            }
            if episode_numbers.is_empty() {
                episode_numbers = info.episodes;
            }
        }
    }

    let year = item
        .get("ProductionYear")
        .and_then(|v| v.as_u64())
        .and_then(|n| u32::try_from(n).ok());
    let rating = item.get("CommunityRating").and_then(|v| v.as_f64());
    let tmdb_id = provider_id_ci(item, "Tmdb");
    let imdb_id = provider_id_ci(item, "Imdb");
    let overview = item
        .get("Overview")
        .and_then(|v| v.as_str())
        .map(str::trim)
        .unwrap_or_default()
        .to_string();
    let item_path = item
        .get("Path")
        .and_then(|v| v.as_str())
        .map(str::trim)
        .unwrap_or_default()
        .to_string();

    let item_id = item
        .get("Id")
        .and_then(|v| v.as_str())
        .map(str::trim)
        .unwrap_or_default()
        .to_string();
    let series_id = item
        .get("SeriesId")
        .and_then(|v| v.as_str())
        .map(str::trim)
        .unwrap_or_default()
        .to_string();

    let (poster_bytes, poster_content_type) = match uploaded_image {
        Some((bytes, ctype)) if !bytes.is_empty() => (Some(bytes), Some(ctype)),
        _ => (None, None),
    };

    let raw_lib_name = payload
        .get("LibraryName")
        .or_else(|| item.get("LibraryName"))
        .and_then(|v| v.as_str())
        .map(str::trim)
        .unwrap_or_default()
        .to_string();

    let mut specs = extract_media_specs_from_emby_item(item);
    let (mp_movie_tpl, mp_tv_tpl) = mp
        .map(|m| (m.movie_rename_format.as_str(), m.tv_rename_format.as_str()))
        .unwrap_or(("", ""));
    if !mp_movie_tpl.trim().is_empty() || !mp_tv_tpl.trim().is_empty() {
        specs.merge_fallback(
            parse_media_specs_with_templates(&item_path, &media_kind, mp_movie_tpl, mp_tv_tpl)
                .specs,
        );
        if specs.release_group.is_empty() {
            specs.merge_fallback(
                parse_media_specs_with_templates(item_name, &media_kind, mp_movie_tpl, mp_tv_tpl)
                    .specs,
            );
        }
    } else {
        specs.merge_fallback(parse_media_specs(&item_path));
        if specs.release_group.is_empty() {
            specs.merge_fallback(parse_media_specs(item_name));
        }
    }

    let card = EmbyMediaNotifyCard {
        media_kind,
        title,
        episode_label,
        year,
        rating,
        library_name: raw_lib_name,
        tmdb_id,
        imdb_id,
        overview,
        item_path,
        public_link: public_link.trim().to_string(),
        timestamp: Local::now().format("%Y-%m-%d %H:%M:%S").to_string(),
        item_id: item_id.clone(),
        series_id: series_id.clone(),
        season_number,
        episode_numbers,
        resolution: specs.resolution,
        media_source: specs.source,
        video_codec: specs.video_codec,
        hdr_range: specs.hdr_range,
        bit_depth: specs.bit_depth,
        audio_codec: specs.audio_codec,
        release_group: specs.release_group,
        language: specs.language,
        suppress_path_spec_fallback: false,
        poster_bytes,
        poster_content_type,
    };
    (card, item_id, series_id)
}

fn extract_media_specs_from_emby_item(item: &serde_json::Value) -> ParsedMediaSpecs {
    let streams = item
        .get("MediaSources")
        .and_then(|v| v.as_array())
        .and_then(|a| a.first())
        .and_then(|src| src.get("MediaStreams"))
        .or_else(|| item.get("MediaStreams"))
        .and_then(|v| v.as_array());
    match streams {
        Some(streams) => extract_media_specs_from_streams(streams),
        None => ParsedMediaSpecs::default(),
    }
}

fn extract_all_media_specs_from_emby_item(
    item: &serde_json::Value,
    media_kind: &str,
    mp_movie_tpl: &str,
    mp_tv_tpl: &str,
) -> Vec<ParsedMediaSpecs> {
    let item_path = item
        .get("Path")
        .and_then(|v| v.as_str())
        .map(str::trim)
        .unwrap_or_default();
    let parse_path = |path: &str| {
        if path.is_empty() {
            ParsedMediaSpecs::default()
        } else {
            parse_media_specs_with_templates(path, media_kind, mp_movie_tpl, mp_tv_tpl).specs
        }
    };

    if let Some(sources) = item.get("MediaSources").and_then(|v| v.as_array()) {
        if !sources.is_empty() {
            let mut list = Vec::with_capacity(sources.len());
            for src in sources {
                let mut specs = src
                    .get("MediaStreams")
                    .and_then(|v| v.as_array())
                    .map(|s| extract_media_specs_from_streams(s))
                    .unwrap_or_default();
                let src_path = src
                    .get("Path")
                    .and_then(|v| v.as_str())
                    .map(str::trim)
                    .filter(|p| !p.is_empty())
                    .unwrap_or(item_path);
                specs.merge_fallback(parse_path(src_path));
                list.push(specs);
            }
            return list;
        }
    }

    let mut specs = item
        .get("MediaStreams")
        .and_then(|v| v.as_array())
        .map(|s| extract_media_specs_from_streams(s))
        .unwrap_or_default();
    specs.merge_fallback(parse_path(item_path));
    if specs.resolution.is_empty()
        && specs.source.is_empty()
        && specs.video_codec.is_empty()
        && specs.hdr_range.is_empty()
        && specs.bit_depth.is_empty()
        && specs.audio_codec.is_empty()
        && specs.release_group.is_empty()
        && specs.language.is_empty()
    {
        Vec::new()
    } else {
        vec![specs]
    }
}

fn episode_matches_target(
    ep: &serde_json::Value,
    target_season: Option<u32>,
    target_episodes: &[u32],
) -> bool {
    if let Some(want_season) = target_season {
        let ep_season = ep
            .get("ParentIndexNumber")
            .and_then(|v| v.as_u64())
            .and_then(|n| u32::try_from(n).ok());
        if ep_season != Some(want_season) {
            return false;
        }
    }
    if target_episodes.is_empty() {
        return true;
    }
    let Some(lo) = ep
        .get("IndexNumber")
        .and_then(|v| v.as_u64())
        .and_then(|n| u32::try_from(n).ok())
    else {
        return false;
    };
    let hi = ep
        .get("IndexNumberEnd")
        .and_then(|v| v.as_u64())
        .and_then(|n| u32::try_from(n).ok())
        .filter(|&end| end > lo)
        .unwrap_or(lo);
    target_episodes.iter().any(|&want| want >= lo && want <= hi)
}

fn extract_media_specs_from_streams(streams: &[serde_json::Value]) -> ParsedMediaSpecs {
    let mut specs = ParsedMediaSpecs::default();
    for st in streams {
        let st_type = st.get("Type").and_then(|v| v.as_str()).unwrap_or_default();
        if st_type.eq_ignore_ascii_case("Video") && specs.video_codec.is_empty() {
            let width = st.get("Width").and_then(|v| v.as_u64()).unwrap_or(0);
            let height = st.get("Height").and_then(|v| v.as_u64()).unwrap_or(0);
            if width >= 3600 || height >= 2000 {
                specs.resolution = "2160p".to_string();
            } else if width >= 1800 || height >= 1000 {
                specs.resolution = "1080p".to_string();
            } else if width >= 1200 || height >= 700 {
                specs.resolution = "720p".to_string();
            }
            let codec = st
                .get("Codec")
                .and_then(|v| v.as_str())
                .unwrap_or_default()
                .to_ascii_lowercase();
            specs.video_codec = match codec.as_str() {
                "hevc" | "h265" => "HEVC".to_string(),
                "h264" | "avc" => "AVC".to_string(),
                "av1" => "AV1".to_string(),
                "vp9" => "VP9".to_string(),
                other if !other.is_empty() => other.to_ascii_uppercase(),
                _ => String::new(),
            };
            let vrange = st
                .get("VideoRange")
                .and_then(|v| v.as_str())
                .unwrap_or_default();
            let vrange_title = st
                .get("DisplayTitle")
                .and_then(|v| v.as_str())
                .unwrap_or_default();
            let combined_hdr = format!("{} {}", vrange, vrange_title).to_ascii_lowercase();
            if combined_hdr.contains("dolby") || combined_hdr.contains("dovi") {
                specs.hdr_range = "DoVi".to_string();
            } else if combined_hdr.contains("hdr10+") {
                specs.hdr_range = "HDR10+".to_string();
            } else if combined_hdr.contains("hdr") {
                specs.hdr_range = "HDR".to_string();
            } else if combined_hdr.contains("hlg") {
                specs.hdr_range = "HLG".to_string();
            }
            if let Some(bd) = st.get("BitDepth").and_then(|v| v.as_u64()) {
                if bd >= 10 {
                    specs.bit_depth = format!("{}bit", bd);
                }
            }
        } else if st_type.eq_ignore_ascii_case("Audio") && specs.audio_codec.is_empty() {
            let codec = st
                .get("Codec")
                .and_then(|v| v.as_str())
                .unwrap_or_default()
                .to_ascii_lowercase();
            let title = st
                .get("DisplayTitle")
                .and_then(|v| v.as_str())
                .unwrap_or_default()
                .to_ascii_lowercase();
            specs.audio_codec = if codec.contains("truehd") && title.contains("atmos") {
                "TrueHD Atmos".to_string()
            } else if codec.contains("truehd") {
                "TrueHD".to_string()
            } else if codec == "eac3" && title.contains("atmos") {
                "DDP Atmos".to_string()
            } else if codec == "eac3" {
                "DDP".to_string()
            } else if codec == "ac3" {
                "AC3".to_string()
            } else if codec == "flac" {
                "FLAC".to_string()
            } else if codec == "aac" {
                "AAC".to_string()
            } else if codec == "opus" {
                "Opus".to_string()
            } else if codec.starts_with("dts") {
                if title.contains("hd ma") {
                    "DTS-HD MA".to_string()
                } else {
                    "DTS".to_string()
                }
            } else {
                String::new()
            };
        }
    }

    if specs.language.is_empty() {
        let mut sub_sc = false;
        let mut sub_tc = false;
        let mut audio_lang = String::new();
        for st in streams {
            let st_type = st.get("Type").and_then(|v| v.as_str()).unwrap_or_default();
            let lang = st
                .get("Language")
                .and_then(|v| v.as_str())
                .unwrap_or_default()
                .to_ascii_lowercase();
            let title = st
                .get("DisplayTitle")
                .and_then(|v| v.as_str())
                .unwrap_or_default()
                .to_ascii_lowercase();
            if st_type.eq_ignore_ascii_case("Subtitle") {
                let is_sc = title.contains("简")
                    || title.contains("chs")
                    || title.contains("simplified")
                    || lang == "zh-cn";
                let is_tc = title.contains("繁")
                    || title.contains("cht")
                    || title.contains("traditional")
                    || lang == "zh-tw";
                if is_sc {
                    sub_sc = true;
                }
                if is_tc {
                    sub_tc = true;
                }
                if !is_sc && !is_tc && matches!(lang.as_str(), "chi" | "zho" | "zh") {
                    sub_sc = true;
                }
            } else if st_type.eq_ignore_ascii_case("Audio") && audio_lang.is_empty() {
                audio_lang = match lang.as_str() {
                    "jpn" | "ja" => "日语".to_string(),
                    "chi" | "zho" | "zh" | "cmn" => "国语".to_string(),
                    "yue" => "粤语".to_string(),
                    "eng" | "en" => "英语".to_string(),
                    "kor" | "ko" => "韩语".to_string(),
                    _ => String::new(),
                };
            }
        }
        specs.language = match (sub_sc, sub_tc) {
            (true, true) => "简繁字幕".to_string(),
            (true, false) => "简中字幕".to_string(),
            (false, true) => "繁中字幕".to_string(),
            (false, false) => audio_lang,
        };
    }

    specs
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

pub(super) async fn resolve_emby_library_name(client: &EmbyClient<'_>, item_path: &str) -> String {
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

fn is_valid_emby_item_id(id: &str) -> bool {
    let trimmed = id.trim();
    !trimmed.is_empty()
        && trimmed.len() <= 128
        && trimmed
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b == b'-' || b == b'_')
}

async fn resolve_emby_library_name_via_ancestors(client: &EmbyClient<'_>, item_id: &str) -> String {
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

pub struct EmbyCoverFetchOptions<'a> {
    pub poster_style: &'a str,
    pub tmdb_api_key: &'a str,
    pub local_roots: &'a [String],
    pub moviepilot: Option<&'a MoviePilotConfig>,
    pub blocking_fs_semaphore: Option<Arc<tokio::sync::Semaphore>>,
    pub local_cover_timeout: Option<Duration>,
}

fn resolve_emby_enrichment_target<'a>(
    servers: &'a [EmbyServerConfig],
    payload: &serde_json::Value,
    server_id_hint: Option<&str>,
) -> (Option<&'a EmbyServerConfig>, &'a str) {
    let hints = super::extract_emby_webhook_server_hints(payload, server_id_hint);
    match super::resolve_emby_enrichment_server(servers, hints) {
        super::EmbyServerResolution::Matched(srv) => {
            let api_srv =
                (!srv.host.trim().is_empty() && !srv.api_key.trim().is_empty()).then_some(srv);
            (api_srv, srv.public_host.as_str())
        }
        super::EmbyServerResolution::ExplicitServerUnknown => (None, ""),
        super::EmbyServerResolution::None => {
            let public_link = servers
                .iter()
                .find(|s| s.enabled)
                .map(|s| s.public_host.as_str())
                .unwrap_or("");
            (None, public_link)
        }
    }
}

pub(crate) fn select_emby_public_link_for_webhook<'a>(
    servers: &'a [EmbyServerConfig],
    payload: &serde_json::Value,
    server_id_hint: Option<&str>,
) -> &'a str {
    resolve_emby_enrichment_target(servers, payload, server_id_hint).1
}

async fn read_local_cover_with_guard(
    item_path: String,
    local_roots: Vec<String>,
    prefer_backdrop: bool,
    blocking_fs_semaphore: Option<Arc<tokio::sync::Semaphore>>,
    timeout: Duration,
) -> Option<(Vec<u8>, &'static str)> {
    let deadline = tokio::time::Instant::now() + timeout;
    let permit = match blocking_fs_semaphore {
        Some(sem) => match tokio::time::timeout_at(deadline, sem.acquire_owned()).await {
            Ok(Ok(permit)) => Some(permit),
            Ok(Err(_)) => return None,
            Err(_) => {
                tracing::debug!(
                    "Local cover scan timed out waiting for blocking_fs_semaphore; falling back to remote cover"
                );
                return None;
            }
        },
        None => None,
    };

    let remaining = deadline.saturating_duration_since(tokio::time::Instant::now());
    if remaining.is_zero() {
        return None;
    }

    let join = tokio::task::spawn_blocking(move || {
        let _permit = permit;
        try_read_local_cover_bytes(&item_path, &local_roots, prefer_backdrop)
    });
    match tokio::time::timeout(remaining, join).await {
        Ok(Ok(res)) => res,
        Ok(Err(_)) => None,
        Err(_) => {
            tracing::debug!("Local cover scan timed out; falling back to remote cover");
            None
        }
    }
}

fn image_content_type_for_ext(ext: &str) -> Option<&'static str> {
    match ext.to_ascii_lowercase().as_str() {
        "jpg" | "jpeg" => Some("image/jpeg"),
        "png" => Some("image/png"),
        "webp" => Some("image/webp"),
        _ => None,
    }
}

fn is_safe_tmdb_image_path(raw: &str) -> bool {
    let s = raw.trim();
    s.starts_with('/')
        && s.len() >= 4
        && s.len() <= 128
        && !s.contains("..")
        && s.bytes()
            .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'/' | b'.' | b'_' | b'-'))
}

fn try_read_local_cover_bytes(
    item_path: &str,
    local_roots: &[String],
    prefer_backdrop: bool,
) -> Option<(Vec<u8>, &'static str)> {
    use std::path::{Path, PathBuf};

    let canon_roots: Vec<PathBuf> = local_roots
        .iter()
        .map(|r| r.trim())
        .filter(|r| !r.is_empty())
        .filter_map(|r| crate::path_utils::canonicalize_clean(Path::new(r)).ok())
        .filter(|p| p.is_dir())
        .collect();
    if canon_roots.is_empty() {
        return None;
    }

    let trimmed = item_path.trim();
    if trimmed.is_empty() {
        return None;
    }

    let item_stem_low = Path::new(trimmed)
        .file_stem()
        .and_then(|s| s.to_str())
        .map(|s| s.trim().to_ascii_lowercase())
        .filter(|s| !s.is_empty());

    let mut candidate_dirs: Vec<PathBuf> = Vec::new();
    let push_confined_dir = |cand: &Path, out: &mut Vec<PathBuf>| {
        let Ok(canon) = crate::path_utils::canonicalize_clean(cand) else {
            return;
        };
        if !canon.is_dir() {
            return;
        }
        if canon_roots
            .iter()
            .any(|root| crate::path_utils::path_strictly_within(&canon, root))
            && !out
                .iter()
                .any(|existing| crate::path_utils::path_eq(existing, &canon))
        {
            out.push(canon);
        }
    };

    let direct_path = Path::new(trimmed);
    if let Some(parent) = direct_path.parent() {
        push_confined_dir(parent, &mut candidate_dirs);
        if let Some(grand) = parent.parent() {
            push_confined_dir(grand, &mut candidate_dirs);
        }
    }

    let norm = trimmed.replace('\\', "/");
    let norm_segs: Vec<&str> = norm
        .split('/')
        .map(str::trim)
        .filter(|s| {
            !s.is_empty()
                && *s != "."
                && *s != ".."
                && !(s.len() == 2
                    && s.as_bytes()[0].is_ascii_alphabetic()
                    && s.as_bytes()[1] == b':')
        })
        .collect();
    if norm_segs.len() >= 2 {
        let dir_segs = &norm_segs[..norm_segs.len() - 1];
        for root_path in &canon_roots {
            let max_tail = dir_segs.len().min(4);
            for tail_len in (1..=max_tail).rev() {
                if tail_len == 1 {
                    let leaf = dir_segs[dir_segs.len() - 1].to_ascii_lowercase();
                    if leaf.starts_with("season") || leaf == "specials" || leaf == "extras" {
                        continue;
                    }
                }
                let mut cand = root_path.clone();
                for seg in &dir_segs[dir_segs.len() - tail_len..] {
                    cand.push(seg);
                }
                if cand.is_dir() {
                    push_confined_dir(&cand, &mut candidate_dirs);
                    if let Some(parent) = cand.parent() {
                        if !crate::path_utils::path_eq(parent, root_path.as_path()) {
                            push_confined_dir(parent, &mut candidate_dirs);
                        }
                    }
                    break;
                }
            }
        }
    }

    let stems: &[&str] = if prefer_backdrop {
        &["backdrop", "fanart", "landscape", "thumb"]
    } else {
        &["poster", "folder", "cover"]
    };

    for dir in candidate_dirs {
        let Ok(rd) = std::fs::read_dir(&dir) else {
            continue;
        };
        let mut matches: Vec<(usize, String, PathBuf, &'static str)> = Vec::new();
        for entry in rd.flatten() {
            let path = entry.path();
            if !path.is_file() {
                continue;
            }
            let Some(ext) = path.extension().and_then(|s| s.to_str()) else {
                continue;
            };
            let Some(ctype) = image_content_type_for_ext(ext) else {
                continue;
            };
            let Some(stem) = path.file_stem().and_then(|s| s.to_str()) else {
                continue;
            };
            let stem_low = stem.to_ascii_lowercase();
            if let Some(rank) = stems.iter().position(|&wanted| {
                stem_low == wanted
                    || item_stem_low
                        .as_deref()
                        .is_some_and(|item_st| stem_low == format!("{}-{}", item_st, wanted))
            }) {
                matches.push((rank, stem_low, path, ctype));
            }
        }
        matches.sort_by(|a, b| a.0.cmp(&b.0).then_with(|| a.1.cmp(&b.1)));
        for (_, _, path, ctype) in matches {
            let Ok(canon_file) = crate::path_utils::canonicalize_clean(&path) else {
                continue;
            };
            if !canon_roots
                .iter()
                .any(|root| crate::path_utils::path_strictly_within(&canon_file, root))
            {
                continue;
            }
            let Ok(meta) = std::fs::metadata(&canon_file) else {
                continue;
            };
            if meta.len() == 0 || meta.len() > MAX_EMBY_POSTER_BYTES as u64 {
                continue;
            }
            if let Ok(bytes) = std::fs::read(&canon_file) {
                if !bytes.is_empty() && bytes.len() <= MAX_EMBY_POSTER_BYTES {
                    return Some((bytes, ctype));
                }
            }
        }
    }
    None
}

pub(super) async fn fetch_tmdb_cover_bytes(
    dispatcher: &IntegrationDispatcher,
    http_client: &reqwest::Client,
    tmdb_api_key: &str,
    media_kind: &str,
    tmdb_id: &str,
    prefer_backdrop: bool,
) -> Option<(Vec<u8>, &'static str)> {
    let key = tmdb_api_key.trim();
    let tid = tmdb_id.trim();
    if key.is_empty() || tid.is_empty() || !tid.chars().all(|c| c.is_ascii_digit()) {
        return None;
    }
    let kind = if media_kind.eq_ignore_ascii_case("movie") {
        "movie"
    } else {
        "tv"
    };
    let cache_key = format!(
        "tmdb_cover|{}|{}|{}",
        kind,
        tid,
        if prefer_backdrop {
            "backdrop"
        } else {
            "poster"
        }
    );
    if let Some(hit) = dispatcher.poster_cache.lock().get_fresh(&cache_key) {
        return Some(hit);
    }

    let key_lock = get_poster_fetch_lock(dispatcher, &cache_key);
    let _flight_guard = key_lock.lock().await;
    if let Some(hit) = dispatcher.poster_cache.lock().get_fresh(&cache_key) {
        return Some(hit);
    }
    let _permit = dispatcher.remote_cover_semaphore.acquire().await.ok()?;

    #[cfg(test)]
    let (tmdb_api_base, tmdb_image_base) = (
        dispatcher
            .tmdb_api_base
            .as_deref()
            .unwrap_or("https://api.themoviedb.org")
            .trim_end_matches('/'),
        dispatcher
            .tmdb_image_base
            .as_deref()
            .unwrap_or("https://image.tmdb.org")
            .trim_end_matches('/'),
    );
    #[cfg(not(test))]
    let (tmdb_api_base, tmdb_image_base) = ("https://api.themoviedb.org", "https://image.tmdb.org");

    let is_bearer_token = key.starts_with("eyJ") || key.len() > 64;
    let meta_url = format!("{}/3/{}/{}", tmdb_api_base, kind, tid);
    let mut req = http_client.get(&meta_url).timeout(Duration::from_secs(8));
    if is_bearer_token {
        req = req.bearer_auth(key);
    } else {
        req = req.query(&[("api_key", key)]);
    }
    let (resp, mut pending_metric) = send_measured_deferred(IntegrationTarget::Tmdb, req)
        .await
        .ok()?;
    if !resp.status().is_success() {
        drain_and_discard(resp, MAX_DRAIN_BYTES).await;
        return None;
    }
    let body: serde_json::Value = match read_bounded_json(resp, MAX_JSON_RESPONSE_BYTES).await {
        Ok(val) => {
            if let Some(m) = pending_metric.take() {
                m.record(IntegrationOutcome::Success);
            }
            val
        }
        Err(err) => {
            if let Some(m) = pending_metric.take() {
                m.record(outcome_for_body_error(&err));
            }
            tracing::warn!(
                media_kind = %kind,
                tmdb_id = %tid,
                error = %err,
                "TMDB metadata JSON response read or parse failed"
            );
            return None;
        }
    };
    let backdrop_path = body
        .get("backdrop_path")
        .and_then(|v| v.as_str())
        .map(str::trim)
        .filter(|s| is_safe_tmdb_image_path(s));
    let poster_path = body
        .get("poster_path")
        .and_then(|v| v.as_str())
        .map(str::trim)
        .filter(|s| is_safe_tmdb_image_path(s));

    let image_url = if prefer_backdrop {
        backdrop_path
            .map(|p| format!("{}/t/p/w1280{}", tmdb_image_base, p))
            .or_else(|| poster_path.map(|p| format!("{}/t/p/w780{}", tmdb_image_base, p)))
    } else {
        poster_path
            .map(|p| format!("{}/t/p/w780{}", tmdb_image_base, p))
            .or_else(|| backdrop_path.map(|p| format!("{}/t/p/w1280{}", tmdb_image_base, p)))
    }?;

    fetch_cached_image_url_unlocked(
        dispatcher,
        http_client,
        IntegrationTarget::Tmdb,
        &cache_key,
        &image_url,
    )
    .await
    .ok()
}

pub(super) async fn enrich_emby_media_card(
    dispatcher: &IntegrationDispatcher,
    servers: &[EmbyServerConfig],
    payload: &serde_json::Value,
    uploaded_image: Option<(Vec<u8>, &'static str)>,
) -> EmbyMediaNotifyCard {
    enrich_emby_media_card_with_options(
        dispatcher,
        servers,
        payload,
        uploaded_image,
        None,
        None,
        None,
    )
    .await
}

pub(super) async fn fetch_emby_batch_item_specs(
    dispatcher: &IntegrationDispatcher,
    servers: &[EmbyServerConfig],
    primary_payload: &serde_json::Value,
    server_id_hint: Option<&str>,
    item_ids: &[String],
    moviepilot: Option<&MoviePilotConfig>,
) -> Vec<ParsedMediaSpecs> {
    if item_ids.is_empty() {
        return Vec::new();
    }
    let (Some(srv), _) = resolve_emby_enrichment_target(servers, primary_payload, server_id_hint)
    else {
        return Vec::new();
    };
    let ids_param = item_ids
        .iter()
        .map(|s| s.trim())
        .filter(|s| !s.is_empty())
        .collect::<Vec<_>>()
        .join(",");
    if ids_param.is_empty() {
        return Vec::new();
    }
    let client = EmbyClient::from_server(dispatcher, srv);
    let Some(body) = client
        .get_json_opt::<serde_json::Value>(
            "/emby/Items",
            &[("Ids", ids_param.as_str()), ("Fields", "Path,MediaSources")],
            Duration::from_secs(5),
        )
        .await
    else {
        return Vec::new();
    };
    let mp_movie_tpl = moviepilot
        .map(|m| m.movie_rename_format.as_str())
        .unwrap_or_default();
    let mp_tv_tpl = moviepilot
        .map(|m| m.tv_rename_format.as_str())
        .unwrap_or_default();
    let mut specs = Vec::new();
    if let Some(items) = body.get("Items").and_then(|v| v.as_array()) {
        for item in items {
            specs.extend(extract_all_media_specs_from_emby_item(
                item,
                "episode",
                mp_movie_tpl,
                mp_tv_tpl,
            ));
        }
    }
    specs
}

pub(super) async fn enrich_emby_media_card_with_options(
    dispatcher: &IntegrationDispatcher,
    servers: &[EmbyServerConfig],
    payload: &serde_json::Value,
    uploaded_image: Option<(Vec<u8>, &'static str)>,
    http_client: Option<&reqwest::Client>,
    cover_opts: Option<&EmbyCoverFetchOptions<'_>>,
    server_id_hint: Option<&str>,
) -> EmbyMediaNotifyCard {
    let prefer_backdrop = cover_opts
        .map(|o| !o.poster_style.trim().eq_ignore_ascii_case("poster"))
        .unwrap_or(true);
    let (srv_opt, public_link) = resolve_emby_enrichment_target(servers, payload, server_id_hint);

    let mp_cfg = cover_opts.and_then(|o| o.moviepilot);
    let (mut card, item_id, series_id) =
        parse_emby_media_card_from_payload_with_mp(payload, public_link, None, mp_cfg);

    let primary_id = if !series_id.is_empty() {
        series_id.as_str()
    } else {
        item_id.as_str()
    };
    let mp_movie_tpl = mp_cfg
        .map(|m| m.movie_rename_format.as_str())
        .unwrap_or_default();
    let mp_tv_tpl = mp_cfg
        .map(|m| m.tv_rename_format.as_str())
        .unwrap_or_default();

    let mut cur_specs = ParsedMediaSpecs {
        resolution: card.resolution.clone(),
        source: card.media_source.clone(),
        video_codec: card.video_codec.clone(),
        hdr_range: card.hdr_range.clone(),
        bit_depth: card.bit_depth.clone(),
        audio_codec: card.audio_codec.clone(),
        release_group: card.release_group.clone(),
        language: card.language.clone(),
    };
    if !card.item_path.trim().is_empty() {
        let tpl_parsed = parse_media_specs_with_templates(
            &card.item_path,
            &card.media_kind,
            mp_movie_tpl,
            mp_tv_tpl,
        );
        cur_specs.merge_fallback(tpl_parsed.specs);
    }

    let mut group_consensus: Option<SpecsConsensus> = None;

    if let Some(srv) = srv_opt {
        let client = EmbyClient::from_server(dispatcher, srv);

        let needs_specs = cur_specs.resolution.is_empty()
            || cur_specs.video_codec.is_empty()
            || cur_specs.audio_codec.is_empty()
            || cur_specs.release_group.is_empty();
        let needs_meta = (!primary_id.is_empty() || !item_id.is_empty())
            && (card.overview.is_empty()
                || card.rating.is_none()
                || card.tmdb_id.is_empty()
                || card.imdb_id.is_empty()
                || card.item_path.is_empty()
                || needs_specs
                || (card.media_kind == "episode" && !series_id.is_empty()));

        if needs_meta {
            let mut query_ids: Vec<&str> = Vec::with_capacity(2);
            if !primary_id.is_empty() {
                query_ids.push(primary_id);
            }
            if !item_id.is_empty() && item_id.as_str() != primary_id {
                query_ids.push(item_id.as_str());
            }
            let ids_param = query_ids.join(",");
            if let Some(body) = client
                .get_json_opt::<serde_json::Value>(
                    "/emby/Items",
                    &[
                        ("Ids", ids_param.as_str()),
                        (
                            "Fields",
                            "Overview,ProviderIds,Path,CommunityRating,ProductionYear,MediaSources",
                        ),
                    ],
                    Duration::from_secs(5),
                )
                .await
            {
                if let Some(items) = body.get("Items").and_then(|v| v.as_array()) {
                    let meta_item = items
                        .iter()
                        .find(|it| {
                            it.get("Id")
                                .and_then(|v| v.as_str())
                                .is_some_and(|id| id == primary_id)
                        })
                        .or_else(|| items.first());
                    let media_item = if !item_id.is_empty() && item_id.as_str() != primary_id {
                        items
                            .iter()
                            .find(|it| {
                                it.get("Id")
                                    .and_then(|v| v.as_str())
                                    .is_some_and(|id| id == item_id)
                            })
                            .or(meta_item)
                    } else {
                        meta_item
                    };

                    if let Some(it) = meta_item {
                        let fetched_overview = it
                            .get("Overview")
                            .and_then(|v| v.as_str())
                            .map(str::trim)
                            .unwrap_or_default();
                        if !fetched_overview.is_empty()
                            && (card.overview.is_empty() || !series_id.is_empty())
                        {
                            card.overview = fetched_overview.to_string();
                        }
                        if let Some(r) = it.get("CommunityRating").and_then(|v| v.as_f64()) {
                            if card.rating.is_none() || !series_id.is_empty() {
                                card.rating = Some(r);
                            }
                        }
                        let fetched_tmdb = provider_id_ci(it, "Tmdb");
                        if !fetched_tmdb.is_empty()
                            && (card.tmdb_id.is_empty() || !series_id.is_empty())
                        {
                            card.tmdb_id = fetched_tmdb;
                        }
                        let fetched_imdb = provider_id_ci(it, "Imdb");
                        if !fetched_imdb.is_empty()
                            && (card.imdb_id.is_empty() || !series_id.is_empty())
                        {
                            card.imdb_id = fetched_imdb;
                        }
                        if card.year.is_none() {
                            card.year = it
                                .get("ProductionYear")
                                .and_then(|v| v.as_u64())
                                .and_then(|n| u32::try_from(n).ok());
                        }
                    }

                    if let Some(mit) = media_item {
                        if let Some(p) = mit.get("Path").and_then(|v| v.as_str()) {
                            let trimmed_p = p.trim();
                            if !trimmed_p.is_empty()
                                && (card.item_path.is_empty()
                                    || (!card.item_path.contains('.') && trimmed_p.contains('.')))
                            {
                                card.item_path = trimmed_p.to_string();
                            }
                        }
                        let fetched_variants = extract_all_media_specs_from_emby_item(
                            mit,
                            &card.media_kind,
                            mp_movie_tpl,
                            mp_tv_tpl,
                        );
                        if fetched_variants.len() > 1 {
                            let mut consensus = SpecsConsensus::default();
                            for variant in &fetched_variants {
                                consensus.fold(variant);
                            }
                            cur_specs = consensus.resolved_specs();
                            group_consensus = Some(consensus);
                        } else {
                            let mut fetched_specs = extract_media_specs_from_emby_item(mit);
                            if !card.item_path.is_empty() {
                                let tpl_res = parse_media_specs_with_templates(
                                    &card.item_path,
                                    &card.media_kind,
                                    mp_movie_tpl,
                                    mp_tv_tpl,
                                );
                                fetched_specs.merge_fallback(tpl_res.specs);
                            }
                            // Prefer real Emby MediaStreams for video/audio codecs while keeping parsed group/source.
                            let prev_group = cur_specs.release_group.clone();
                            let prev_source = cur_specs.source.clone();
                            let prev_lang = cur_specs.language.clone();
                            let mut merged = fetched_specs;
                            if !prev_group.is_empty() && merged.release_group.is_empty() {
                                merged.release_group = prev_group;
                            }
                            if !prev_source.is_empty() && merged.source.is_empty() {
                                merged.source = prev_source;
                            }
                            if !prev_lang.is_empty() {
                                merged.language = prev_lang;
                            }
                            merged.merge_fallback(cur_specs);
                            cur_specs = merged;
                        }
                    }
                }
            }
        }

        // Emby grouped Series/Season webhooks only carry the folder path and no MediaSources.
        // Drill down to matching child Episodes and apply homogeneous-only consensus:
        // show specs when all matched episodes agree; omit conflicting quality or release_group.
        let item_type = payload
            .get("Item")
            .and_then(|v| v.get("Type"))
            .and_then(|v| v.as_str())
            .unwrap_or_default();
        let container_parent_id = if !item_id.is_empty() {
            item_id.as_str()
        } else {
            series_id.as_str()
        };
        // Never pass a Season item_id to `/emby/Shows/{id}/Episodes`, which expects a Series ID.
        let series_lookup_id = if !series_id.is_empty() {
            series_id.as_str()
        } else if item_type == "Series" {
            item_id.as_str()
        } else {
            ""
        };
        // Always allow drill-down for Series/Season containers even if the folder name contains
        // a resolution token such as `1080p` or `4K`.
        let should_drill_down = group_consensus.is_none()
            && (!container_parent_id.is_empty() || !series_lookup_id.is_empty())
            && (card.media_kind == "series"
                || (card.item_path.is_empty()
                    && cur_specs.resolution.is_empty()
                    && cur_specs.release_group.is_empty()));
        if should_drill_down {
            let mut consensus = SpecsConsensus::default();
            let mut matched_samples = 0usize;
            let fold_episodes = |body: &serde_json::Value,
                                 consensus: &mut SpecsConsensus|
             -> usize {
                let mut count = 0usize;
                if let Some(episodes) = body.get("Items").and_then(|v| v.as_array()) {
                    for ep in episodes {
                        if !episode_matches_target(ep, card.season_number, &card.episode_numbers) {
                            continue;
                        }
                        for variant in extract_all_media_specs_from_emby_item(
                            ep,
                            "episode",
                            mp_movie_tpl,
                            mp_tv_tpl,
                        ) {
                            consensus.fold(&variant);
                            count += 1;
                        }
                    }
                }
                count
            };

            if !container_parent_id.is_empty() && card.media_kind == "series" {
                if let Some(body) = client
                    .get_json_opt::<serde_json::Value>(
                        "/emby/Items",
                        &[
                            ("ParentId", container_parent_id),
                            ("IncludeItemTypes", "Episode"),
                            ("Recursive", "true"),
                            ("SortBy", "DateCreated"),
                            ("SortOrder", "Descending"),
                            ("Limit", "200"),
                            ("Fields", "Path,MediaSources"),
                        ],
                        Duration::from_secs(5),
                    )
                    .await
                {
                    matched_samples += fold_episodes(&body, &mut consensus);
                }
            }

            if matched_samples == 0 && !series_lookup_id.is_empty() {
                let trimmed_series_id = series_lookup_id.trim();
                if is_valid_emby_item_id(trimmed_series_id) {
                    let shows_path = format!("/emby/Shows/{}/Episodes", trimmed_series_id);
                    let season_str = card.season_number.map(|s| s.to_string());
                    let mut query: Vec<(&str, &str)> = vec![("Fields", "Path,MediaSources")];
                    if let Some(ref s) = season_str {
                        query.push(("Season", s.as_str()));
                    }
                    if let Some(body) = client
                        .get_json_opt::<serde_json::Value>(
                            &shows_path,
                            &query,
                            Duration::from_secs(5),
                        )
                        .await
                    {
                        matched_samples += fold_episodes(&body, &mut consensus);
                    }
                } else {
                    tracing::debug!(
                        series_lookup_id = %series_lookup_id,
                        "Skipping Emby episode lookup for invalid series ID"
                    );
                }
            }

            if matched_samples > 0 {
                cur_specs = consensus.resolved_specs();
                group_consensus = Some(consensus);
            } else {
                tracing::debug!(
                    media_kind = %card.media_kind,
                    item_id = %item_id,
                    series_id = %series_id,
                    season = ?card.season_number,
                    episodes = ?card.episode_numbers,
                    "Emby grouped/pathless episode drill-down found no matching episode specs"
                );
            }
        }

        if card.library_name.is_empty() && !card.item_path.is_empty() {
            card.library_name = resolve_emby_library_name(&client, &card.item_path).await;
        }
        if card.library_name.is_empty() {
            for cand in [item_id.as_str(), primary_id] {
                if !cand.is_empty() {
                    let name = resolve_emby_library_name_via_ancestors(&client, cand).await;
                    if !name.is_empty() {
                        card.library_name = name;
                        break;
                    }
                }
            }
        }
    }

    let mut mp_cover_url = String::new();
    if let Some(mp) = mp_cfg {
        let missing_group = cur_specs.release_group.is_empty()
            && !group_consensus
                .as_ref()
                .is_some_and(SpecsConsensus::has_release_group_conflict);
        let missing_res = cur_specs.resolution.is_empty()
            && !group_consensus
                .as_ref()
                .is_some_and(SpecsConsensus::has_resolution_conflict);
        let missing_any = card.rating.is_none()
            || missing_group
            || missing_res
            || card.tmdb_id.is_empty()
            || card.overview.is_empty();
        if mp.enabled && mp.enable_recognize_fallback && missing_any {
            let query_name = if !card.item_path.trim().is_empty() {
                card.item_path
                    .rsplit(['/', '\\'])
                    .next()
                    .unwrap_or(&card.item_path)
                    .trim()
            } else {
                card.title.trim()
            };
            if let Some(rec) =
                super::moviepilot::recognize_media_fallback(dispatcher, mp, query_name).await
            {
                cur_specs.merge_fallback(rec.specs);
                if let Some(ref consensus) = group_consensus {
                    consensus.apply_conflicts_to(&mut cur_specs);
                }
                if card.rating.is_none() {
                    card.rating = rec.rating;
                }
                if card.tmdb_id.is_empty() && !rec.tmdb_id.is_empty() {
                    card.tmdb_id = rec.tmdb_id;
                }
                if card.imdb_id.is_empty() && !rec.imdb_id.is_empty() {
                    card.imdb_id = rec.imdb_id;
                }
                if card.overview.is_empty() && !rec.overview.is_empty() {
                    card.overview = rec.overview;
                }
                if card.year.is_none() {
                    card.year = rec.year;
                }
                mp_cover_url = if prefer_backdrop {
                    if !rec.backdrop_url.is_empty() {
                        rec.backdrop_url
                    } else {
                        rec.poster_url
                    }
                } else if !rec.poster_url.is_empty() {
                    rec.poster_url
                } else {
                    rec.backdrop_url
                };
            }
        }
    }

    card.resolution = cur_specs.resolution;
    card.media_source = cur_specs.source;
    card.video_codec = cur_specs.video_codec;
    card.hdr_range = cur_specs.hdr_range;
    card.bit_depth = cur_specs.bit_depth;
    card.audio_codec = cur_specs.audio_codec;
    card.release_group = cur_specs.release_group;
    card.language = cur_specs.language;
    if group_consensus
        .as_ref()
        .is_some_and(SpecsConsensus::has_any_conflict)
    {
        card.suppress_path_spec_fallback = true;
    }

    let local_roots_owned: Vec<String> = cover_opts
        .map(|o| o.local_roots.to_vec())
        .unwrap_or_default();
    if !local_roots_owned.is_empty() && !card.item_path.trim().is_empty() {
        let sem = cover_opts.and_then(|o| o.blocking_fs_semaphore.clone());
        let timeout = cover_opts
            .and_then(|o| o.local_cover_timeout)
            .unwrap_or(DEFAULT_LOCAL_COVER_TIMEOUT);
        if let Some((bytes, ctype)) = read_local_cover_with_guard(
            card.item_path.clone(),
            local_roots_owned,
            prefer_backdrop,
            sem,
            timeout,
        )
        .await
        {
            card.poster_bytes = Some(bytes);
            card.poster_content_type = Some(ctype);
        }
    }

    if card.poster_bytes.is_none() {
        if let (Some(opts), Some(cli)) = (cover_opts, http_client) {
            if let Some((bytes, ctype)) = fetch_tmdb_cover_bytes(
                dispatcher,
                cli,
                opts.tmdb_api_key,
                &card.media_kind,
                &card.tmdb_id,
                prefer_backdrop,
            )
            .await
            {
                card.poster_bytes = Some(bytes);
                card.poster_content_type = Some(ctype);
            }
        }
    }

    if card.poster_bytes.is_none() && !mp_cover_url.is_empty() {
        if let Some(cli) = http_client {
            let (resolved_url, image_target) = if mp_cover_url.starts_with('/')
                && is_safe_tmdb_image_path(&mp_cover_url)
            {
                let size = if prefer_backdrop { "w1280" } else { "w780" };
                (
                    format!("https://image.tmdb.org/t/p/{}{}", size, mp_cover_url),
                    IntegrationTarget::Tmdb,
                )
            } else if mp_cover_url.starts_with("http://") || mp_cover_url.starts_with("https://") {
                let target = if url::Url::parse(&mp_cover_url)
                    .ok()
                    .and_then(|u| u.host_str().map(str::to_ascii_lowercase))
                    .is_some_and(|h| h == "image.tmdb.org" || h.ends_with(".tmdb.org"))
                {
                    IntegrationTarget::Tmdb
                } else {
                    IntegrationTarget::MoviePilot
                };
                (mp_cover_url.clone(), target)
            } else {
                (String::new(), IntegrationTarget::MoviePilot)
            };
            if !resolved_url.is_empty() {
                let cache_key = format!("mp_cover:{}", resolved_url);
                if let Ok((bytes, ctype)) =
                    fetch_cached_image_url(dispatcher, cli, image_target, &cache_key, &resolved_url)
                        .await
                {
                    if !bytes.is_empty() {
                        card.poster_bytes = Some(bytes);
                        card.poster_content_type = Some(ctype);
                    }
                }
            }
        }
    }

    if !prefer_backdrop && card.poster_bytes.is_none() {
        if let Some((bytes, ctype)) = uploaded_image.as_ref() {
            if !bytes.is_empty() {
                card.poster_bytes = Some(bytes.clone());
                card.poster_content_type = Some(*ctype);
            }
        }
    }

    if card.poster_bytes.is_none() {
        if let Some(srv) = srv_opt {
            let variants: &[(&str, u32)] = if prefer_backdrop {
                &[("Backdrop/0", 1280), ("Thumb", 1280), ("Primary", 780)]
            } else {
                &[("Primary", 780), ("Backdrop/0", 1280), ("Thumb", 1280)]
            };
            let mut candidate_ids: Vec<&str> = Vec::with_capacity(2);
            let trimmed_primary = primary_id.trim();
            if is_valid_emby_item_id(trimmed_primary) {
                candidate_ids.push(trimmed_primary);
            }
            let trimmed_item = item_id.trim();
            if is_valid_emby_item_id(trimmed_item) && trimmed_item != trimmed_primary {
                candidate_ids.push(trimmed_item);
            }
            'outer: for &(variant, max_w) in variants {
                for &candidate_id in &candidate_ids {
                    if let Ok((bytes, ctype)) =
                        proxy_emby_image_variant(dispatcher, srv, candidate_id, variant, max_w, 88)
                            .await
                    {
                        if !bytes.is_empty() {
                            card.poster_bytes = Some(bytes);
                            card.poster_content_type = Some(ctype);
                            break 'outer;
                        }
                    }
                }
            }
        }
    }

    if card.poster_bytes.is_none() {
        if let Some((bytes, ctype)) = uploaded_image {
            if !bytes.is_empty() {
                card.poster_bytes = Some(bytes);
                card.poster_content_type = Some(ctype);
            }
        }
    }

    card
}

#[cfg(test)]
mod cover_pipeline_tests {
    use super::try_read_local_cover_bytes;

    #[test]
    fn test_local_cover_prefers_backdrop_or_poster_and_checks_parent_series_dir() {
        let tmp = tempfile::tempdir().unwrap();
        let series_dir = tmp.path().join("Anime").join("Frieren");
        let season_dir = series_dir.join("Season 01");
        std::fs::create_dir_all(&season_dir).unwrap();
        let strm = season_dir.join("ep01.strm");
        std::fs::write(&strm, "http://example/ep01").unwrap();
        std::fs::write(series_dir.join("fanart.jpg"), b"BACKDROP_BYTES").unwrap();
        std::fs::write(series_dir.join("poster.jpg"), b"POSTER_BYTES").unwrap();

        let roots = vec![tmp.path().to_string_lossy().to_string()];
        std::fs::write(season_dir.join("ep99-thumb.jpg"), b"OTHER_EP_THUMB").unwrap();

        let (bd, bd_ct) = try_read_local_cover_bytes(&strm.to_string_lossy(), &roots, true)
            .expect("should read parent fanart.jpg and ignore sibling ep99-thumb.jpg");
        assert_eq!(bd, b"BACKDROP_BYTES");
        assert_eq!(bd_ct, "image/jpeg");

        let (ps, ps_ct) = try_read_local_cover_bytes(&strm.to_string_lossy(), &roots, false)
            .expect("should read parent poster.jpg");
        assert_eq!(ps, b"POSTER_BYTES");
        assert_eq!(ps_ct, "image/jpeg");

        assert!(
            try_read_local_cover_bytes(&strm.to_string_lossy(), &[], true).is_none(),
            "must refuse unconfined reads when local_roots is empty"
        );

        let (mapped, _) = try_read_local_cover_bytes(
            "/emby_mount/Anime/Frieren/Season 01/ep01.strm",
            &roots,
            true,
        )
        .expect("should resolve via local_roots suffix");
        assert_eq!(mapped, b"BACKDROP_BYTES");
    }

    #[tokio::test]
    async fn test_local_cover_respects_blocking_fs_semaphore_and_falls_back_to_remote_on_timeout() {
        use super::{enrich_emby_media_card_with_options, EmbyCoverFetchOptions};
        use crate::integrations::IntegrationDispatcher;
        use crate::models::EmbyServerConfig;
        use axum::{http::header, routing::get, Router};
        use serde_json::json;
        use std::sync::atomic::{AtomicUsize, Ordering};
        use std::sync::Arc;
        use std::time::{Duration, Instant};

        let tmp = tempfile::tempdir().unwrap();
        let series_dir = tmp.path().join("Anime").join("Frieren");
        let season_dir = series_dir.join("Season 01");
        std::fs::create_dir_all(&season_dir).unwrap();
        let strm = season_dir.join("ep01.strm");
        std::fs::write(&strm, "http://example/ep01").unwrap();
        std::fs::write(series_dir.join("fanart.jpg"), b"LOCAL_BACKDROP").unwrap();

        let remote_hits = Arc::new(AtomicUsize::new(0));
        let remote_hits_srv = Arc::clone(&remote_hits);
        let app = Router::new().route(
            "/emby/Items/series-1/Images/Backdrop/0",
            get(move || {
                let hits = Arc::clone(&remote_hits_srv);
                async move {
                    hits.fetch_add(1, Ordering::SeqCst);
                    (
                        [(header::CONTENT_TYPE, "image/jpeg")],
                        b"REMOTE_BACKDROP".to_vec(),
                    )
                }
            }),
        );
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr = listener.local_addr().unwrap();
        let server = tokio::spawn(async move {
            let _ = axum::serve(listener, app).await;
        });

        let dispatcher = IntegrationDispatcher::new().unwrap();
        let srv = EmbyServerConfig {
            id: "emby-local-guard".into(),
            name: "MockEmby".into(),
            enabled: true,
            host: format!("http://{}", addr),
            public_host: String::new(),
            api_key: "secret".into(),
            time_delay: 1,
            refresh_on_strm: true,
            refresh_on_metadata: true,
            refresh_on_wash: true,
            sync_subtitles_via_strm_assistant: false,
            path_mappings: vec![],
        };
        let payload = json!({
            "Event": "library.new",
            "Item": {
                "Id": "ep-1",
                "SeriesId": "series-1",
                "Type": "Episode",
                "Name": "Ep 01",
                "SeriesName": "Frieren",
                "ParentIndexNumber": 1,
                "IndexNumber": 1,
                "Path": strm.to_string_lossy().to_string(),
                "Overview": "Already filled",
                "CommunityRating": 9.1,
                "ProviderIds": { "Tmdb": "12345", "Imdb": "tt12345" },
                "LibraryName": "Anime"
            }
        });

        let sem = Arc::new(tokio::sync::Semaphore::new(1));
        let held_permit = sem.clone().acquire_owned().await.unwrap();
        let roots = vec![tmp.path().to_string_lossy().to_string()];
        let opts_blocked = EmbyCoverFetchOptions {
            poster_style: "backdrop",
            tmdb_api_key: "",
            local_roots: &roots,
            moviepilot: None,
            blocking_fs_semaphore: Some(Arc::clone(&sem)),
            local_cover_timeout: Some(Duration::from_millis(80)),
        };

        let started = Instant::now();
        let card_fallback = enrich_emby_media_card_with_options(
            &dispatcher,
            std::slice::from_ref(&srv),
            &payload,
            None,
            Some(&dispatcher.lan_client),
            Some(&opts_blocked),
            None,
        )
        .await;
        assert!(
            started.elapsed() < Duration::from_secs(1),
            "exhausted blocking_fs_semaphore must time out promptly instead of stalling"
        );
        assert_eq!(
            card_fallback.poster_bytes.as_deref(),
            Some(b"REMOTE_BACKDROP".as_slice()),
            "local cover timeout must degrade cleanly to remote Emby cover"
        );
        assert_eq!(remote_hits.load(Ordering::SeqCst), 1);

        drop(held_permit);
        let opts_open = EmbyCoverFetchOptions {
            poster_style: "backdrop",
            tmdb_api_key: "",
            local_roots: &roots,
            moviepilot: None,
            blocking_fs_semaphore: Some(Arc::clone(&sem)),
            local_cover_timeout: Some(Duration::from_secs(1)),
        };
        let card_local = enrich_emby_media_card_with_options(
            &dispatcher,
            &[srv],
            &payload,
            None,
            Some(&dispatcher.lan_client),
            Some(&opts_open),
            None,
        )
        .await;
        assert_eq!(
            card_local.poster_bytes.as_deref(),
            Some(b"LOCAL_BACKDROP".as_slice()),
            "available permit should read local cover directly"
        );
        assert_eq!(remote_hits.load(Ordering::SeqCst), 1);

        server.abort();
    }

    #[tokio::test]
    async fn test_resolve_emby_library_name_caches_and_coalesces_concurrent_requests() {
        use super::{resolve_emby_library_name, EmbyClient};
        use crate::integrations::IntegrationDispatcher;
        use crate::models::EmbyServerConfig;
        use axum::{routing::get, Json, Router};
        use serde_json::json;
        use std::sync::atomic::{AtomicUsize, Ordering};
        use std::sync::Arc;
        use std::time::Duration;

        let hits = Arc::new(AtomicUsize::new(0));
        let hits_srv = Arc::clone(&hits);
        let app = Router::new().route(
            "/emby/Library/SelectableMediaFolders",
            get(move || {
                let hits = Arc::clone(&hits_srv);
                async move {
                    hits.fetch_add(1, Ordering::SeqCst);
                    tokio::time::sleep(Duration::from_millis(60)).await;
                    Json(json!([
                        {
                            "Name": "AnimeLib",
                            "SubFolders": [
                                { "Path": "/media/anime" }
                            ]
                        }
                    ]))
                }
            }),
        );
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr = listener.local_addr().unwrap();
        let server = tokio::spawn(async move {
            let _ = axum::serve(listener, app).await;
        });

        let dispatcher = IntegrationDispatcher::new().unwrap();
        let srv = EmbyServerConfig {
            id: "emby-cache-1".into(),
            name: "MockEmby".into(),
            enabled: true,
            host: format!("http://{}", addr),
            public_host: String::new(),
            api_key: "secret".into(),
            time_delay: 1,
            refresh_on_strm: true,
            refresh_on_metadata: true,
            refresh_on_wash: true,
            sync_subtitles_via_strm_assistant: false,
            path_mappings: vec![],
        };

        let mut joins = Vec::new();
        for ep in 1..=6u32 {
            let disp = dispatcher.clone();
            let srv_c = srv.clone();
            joins.push(tokio::spawn(async move {
                let client = EmbyClient::from_server(&disp, &srv_c);
                resolve_emby_library_name(&client, &format!("/media/anime/Show/S01E{:02}.strm", ep))
                    .await
            }));
        }
        for j in joins {
            assert_eq!(j.await.unwrap(), "AnimeLib");
        }
        assert_eq!(
            hits.load(Ordering::SeqCst),
            1,
            "concurrent library folder lookups should coalesce into a single Emby request"
        );

        let client = EmbyClient::from_server(&dispatcher, &srv);
        assert_eq!(
            resolve_emby_library_name(&client, "/media/anime/Other/S01E01.strm").await,
            "AnimeLib"
        );
        assert_eq!(
            hits.load(Ordering::SeqCst),
            1,
            "subsequent lookup within TTL should hit cache"
        );

        dispatcher.update_outbound_policy(false, &[]);
        assert_eq!(
            resolve_emby_library_name(&client, "/media/anime/Other/S01E02.strm").await,
            "AnimeLib"
        );
        assert_eq!(
            hits.load(Ordering::SeqCst),
            2,
            "update_outbound_policy must invalidate Emby library folders cache"
        );

        server.abort();
    }

    #[tokio::test]
    async fn test_proxy_emby_image_variant_coalesces_concurrent_requests() {
        use super::super::emby_dashboard::proxy_emby_image_variant;
        use crate::integrations::IntegrationDispatcher;
        use crate::models::EmbyServerConfig;
        use axum::{http::header, routing::get, Router};
        use std::sync::atomic::{AtomicUsize, Ordering};
        use std::sync::Arc;
        use std::time::Duration;

        let hits = Arc::new(AtomicUsize::new(0));
        let hits_srv = Arc::clone(&hits);
        let app = Router::new().route(
            "/emby/Items/series-9/Images/Backdrop/0",
            get(move || {
                let hits = Arc::clone(&hits_srv);
                async move {
                    hits.fetch_add(1, Ordering::SeqCst);
                    tokio::time::sleep(Duration::from_millis(60)).await;
                    (
                        [(header::CONTENT_TYPE, "image/jpeg")],
                        b"IMG_BYTES".to_vec(),
                    )
                }
            }),
        );
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr = listener.local_addr().unwrap();
        let server = tokio::spawn(async move {
            let _ = axum::serve(listener, app).await;
        });

        let dispatcher = IntegrationDispatcher::new().unwrap();
        let srv = EmbyServerConfig {
            id: "emby-img-1".into(),
            name: "MockEmby".into(),
            enabled: true,
            host: format!("http://{}", addr),
            public_host: String::new(),
            api_key: "secret".into(),
            time_delay: 1,
            refresh_on_strm: true,
            refresh_on_metadata: true,
            refresh_on_wash: true,
            sync_subtitles_via_strm_assistant: false,
            path_mappings: vec![],
        };

        let mut joins = Vec::new();
        for _ in 0..5 {
            let disp = dispatcher.clone();
            let srv_c = srv.clone();
            joins.push(tokio::spawn(async move {
                proxy_emby_image_variant(&disp, &srv_c, "series-9", "Backdrop/0", 1280, 88)
                    .await
                    .unwrap()
            }));
        }
        for j in joins {
            let (bytes, ctype) = j.await.unwrap();
            assert_eq!(bytes, b"IMG_BYTES");
            assert_eq!(ctype, "image/jpeg");
        }
        assert_eq!(
            hits.load(Ordering::SeqCst),
            1,
            "concurrent identical remote cover fetches must coalesce via singleflight lock"
        );

        server.abort();
    }

    #[tokio::test]
    async fn test_grouped_series_webhook_drills_down_with_homogeneous_and_mixed_consensus() {
        use super::{
            enrich_emby_media_card_with_options, EmbyCoverFetchOptions, EmbyServerConfig,
            IntegrationDispatcher,
        };
        use axum::{extract::Query, routing::get, Json, Router};
        use std::collections::HashMap;
        use std::sync::Arc;
        use tokio::sync::Mutex;

        let mock_episodes: Arc<Mutex<Vec<serde_json::Value>>> = Arc::new(Mutex::new(Vec::new()));
        let mock_episodes_route = mock_episodes.clone();
        let app = Router::new()
            .route(
                "/emby/Items",
                get(move |Query(params): Query<HashMap<String, String>>| {
                    let episodes_store = mock_episodes_route.clone();
                    async move {
                        if params.get("IncludeItemTypes").map(String::as_str) == Some("Episode") {
                            let items = episodes_store.lock().await.clone();
                            return Json(serde_json::json!({ "Items": items }));
                        }
                        if params.get("Ids").map(String::as_str) == Some("series-100") {
                            return Json(serde_json::json!({
                                "Items": [{
                                    "Id": "series-100",
                                    "Type": "Series",
                                    "Name": "冰剑的魔术师将要统一世界",
                                    "Path": "/mnt2/strm/pilipili/新番连载/冰剑的魔术师将要统一世界 (2023)",
                                    "CommunityRating": 4.7,
                                    "ProviderIds": { "Tmdb": "200777" }
                                }]
                            }));
                        }
                        if params.get("Ids").map(String::as_str) == Some("series-200,ep-mv-1") {
                            return Json(serde_json::json!({
                                "Items": [
                                    {
                                        "Id": "series-200",
                                        "Type": "Series",
                                        "Name": "Fate strange Fake",
                                        "Path": "/mnt2/strm/Anime/Fate strange Fake (2024)"
                                    },
                                    {
                                        "Id": "ep-mv-1",
                                        "Type": "Episode",
                                        "SeriesId": "series-200",
                                        "Path": "/mnt2/strm/Anime/Fate strange Fake (2024)/Season 1/Fate strange Fake S01E01 1080p.简繁内封.绿茶字幕组.strm",
                                        "MediaSources": [
                                            {
                                                "Path": "/mnt2/strm/Anime/Fate strange Fake (2024)/Season 1/Fate strange Fake S01E01 1080p.简繁内封.绿茶字幕组.strm",
                                                "MediaStreams": [
                                                    { "Type": "Video", "Width": 1920, "Height": 1080, "Codec": "hevc" }
                                                ]
                                            },
                                            {
                                                "Path": "/mnt2/strm/Anime/Fate strange Fake (2024)/Season 1/Fate strange Fake S01E01 1080p.x265.ADE.strm",
                                                "MediaStreams": [
                                                    { "Type": "Video", "Width": 1920, "Height": 1080, "Codec": "hevc" }
                                                ]
                                            }
                                        ]
                                    }
                                ]
                            }));
                        }
                        Json(serde_json::json!({ "Items": [] }))
                    }
                }),
            )
            .route(
                "/emby/Shows/series-fallback/Episodes",
                get(|| async {
                    Json(serde_json::json!({
                        "Items": [{
                            "Id": "ep-fb-11",
                            "Type": "Episode",
                            "ParentIndexNumber": 1,
                            "IndexNumber": 11,
                            "Path": "/mnt2/strm/pilipili/新番连载/被流放/Season 1/被流放的开挂魔术师讴歌随心所欲第二人生 S01E11 1080p.简繁特效.Crunchyroll@Nest.strm"
                        }]
                    }))
                }),
            )
            .route(
                "/emby/Library/SelectableMediaFolders",
                get(|| async {
                    Json(serde_json::json!([
                        { "Name": "新番连载", "SubFolders": [{ "Path": "/mnt2/strm/pilipili/新番连载" }] }
                    ]))
                }),
            );

        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr = listener.local_addr().unwrap();
        let server = tokio::spawn(async move {
            let _ = axum::serve(listener, app).await;
        });

        let dispatcher = IntegrationDispatcher::new().unwrap();
        let srv = EmbyServerConfig {
            id: "emby-group-1".into(),
            name: "MockEmby".into(),
            enabled: true,
            host: format!("http://{}", addr),
            public_host: String::new(),
            api_key: "secret".into(),
            time_delay: 1,
            refresh_on_strm: true,
            refresh_on_metadata: true,
            refresh_on_wash: true,
            sync_subtitles_via_strm_assistant: false,
            path_mappings: vec![],
        };
        let opts = EmbyCoverFetchOptions {
            poster_style: "none",
            tmdb_api_key: "",
            local_roots: &[],
            moviepilot: None,
            blocking_fs_semaphore: None,
            local_cover_timeout: None,
        };

        // Case 1: Single-episode grouped Series webhook (S02 E11) drills down to episode .strm
        *mock_episodes.lock().await = vec![
            serde_json::json!({
                "Id": "ep-11",
                "Type": "Episode",
                "ParentIndexNumber": 2,
                "IndexNumber": 11,
                "Path": "/mnt2/strm/pilipili/新番连载/冰剑的魔术师将要统一世界 (2023)/Season 2/冰剑的魔术师将要统一世界 S02E11 1080p.WEB-DL.简繁内封.LoliHouse.strm"
            }),
            serde_json::json!({
                "Id": "ep-10",
                "Type": "Episode",
                "ParentIndexNumber": 2,
                "IndexNumber": 10,
                "Path": "/mnt2/strm/pilipili/新番连载/冰剑的魔术师将要统一世界 (2023)/Season 2/冰剑的魔术师将要统一世界 S02E10 2160p.BDRip.NC-Raws.strm"
            }),
        ];
        let payload_s02e11 = serde_json::json!({
            "Event": "library.new",
            "Title": "冰剑的魔术师将要统一世界: S02E11 已添加",
            "Description": "S02E11 - 第11集",
            "Item": {
                "Id": "series-100",
                "Type": "Series",
                "Name": "冰剑的魔术师将要统一世界",
                "Path": "/mnt2/strm/pilipili/新番连载/冰剑的魔术师将要统一世界 (2023)"
            }
        });
        let card1 = enrich_emby_media_card_with_options(
            &dispatcher,
            std::slice::from_ref(&srv),
            &payload_s02e11,
            None,
            None,
            Some(&opts),
            None,
        )
        .await;
        assert_eq!(card1.episode_label, "S02 E11");
        assert_eq!(card1.resolution, "1080p");
        assert_eq!(card1.media_source, "WEB-DL");
        assert_eq!(card1.release_group, "LoliHouse");

        // Case 2: Multi-episode grouped Series webhook (S02 E01-E02), homogeneous -> show both
        *mock_episodes.lock().await = vec![
            serde_json::json!({
                "Id": "ep-1",
                "Type": "Episode",
                "ParentIndexNumber": 2,
                "IndexNumber": 1,
                "Path": "/mnt2/strm/pilipili/新番连载/冰剑/Season 2/冰剑 S02E01 1080p.WEB-DL.LoliHouse.strm"
            }),
            serde_json::json!({
                "Id": "ep-2",
                "Type": "Episode",
                "ParentIndexNumber": 2,
                "IndexNumber": 2,
                "Path": "/mnt2/strm/pilipili/新番连载/冰剑/Season 2/冰剑 S02E02 1080p.WEB-DL.LoliHouse.strm"
            }),
        ];
        let payload_s02e01_02 = serde_json::json!({
            "Event": "library.new",
            "Description": "S02E01 - Ep1\nS02E02 - Ep2",
            "Item": {
                "Id": "series-100",
                "Type": "Series",
                "Name": "冰剑的魔术师将要统一世界",
                "Path": "/mnt2/strm/pilipili/新番连载/冰剑"
            }
        });
        let card2 = enrich_emby_media_card_with_options(
            &dispatcher,
            std::slice::from_ref(&srv),
            &payload_s02e01_02,
            None,
            None,
            Some(&opts),
            None,
        )
        .await;
        assert_eq!(card2.resolution, "1080p");
        assert_eq!(card2.media_source, "WEB-DL");
        assert_eq!(card2.release_group, "LoliHouse");

        // Case 3: Multi-episode grouped Series webhook, same resolution but different release groups
        *mock_episodes.lock().await = vec![
            serde_json::json!({
                "Id": "ep-1",
                "Type": "Episode",
                "ParentIndexNumber": 2,
                "IndexNumber": 1,
                "Path": "/mnt2/strm/pilipili/新番连载/冰剑/Season 2/冰剑 S02E01 1080p.WEB-DL.LoliHouse.strm"
            }),
            serde_json::json!({
                "Id": "ep-2",
                "Type": "Episode",
                "ParentIndexNumber": 2,
                "IndexNumber": 2,
                "Path": "/mnt2/strm/pilipili/新番连载/冰剑/Season 2/冰剑 S02E02 1080p.WEB-DL.NC-Raws.strm"
            }),
        ];
        let card3 = enrich_emby_media_card_with_options(
            &dispatcher,
            std::slice::from_ref(&srv),
            &payload_s02e01_02,
            None,
            None,
            Some(&opts),
            None,
        )
        .await;
        assert_eq!(card3.resolution, "1080p");
        assert_eq!(card3.media_source, "WEB-DL");
        assert_eq!(
            card3.release_group, "",
            "mixed release groups must not be force-displayed"
        );

        // Case 4: Multi-episode grouped Series webhook, different resolutions & groups -> clear both
        *mock_episodes.lock().await = vec![
            serde_json::json!({
                "Id": "ep-1",
                "Type": "Episode",
                "ParentIndexNumber": 2,
                "IndexNumber": 1,
                "Path": "/mnt2/strm/pilipili/新番连载/冰剑/Season 2/冰剑 S02E01 1080p.WEB-DL.HEVC.LoliHouse.strm"
            }),
            serde_json::json!({
                "Id": "ep-2",
                "Type": "Episode",
                "ParentIndexNumber": 2,
                "IndexNumber": 2,
                "Path": "/mnt2/strm/pilipili/新番连载/冰剑/Season 2/冰剑 S02E02 2160p.WEB-DL.HEVC.NC-Raws.strm"
            }),
        ];
        let card4 = enrich_emby_media_card_with_options(
            &dispatcher,
            std::slice::from_ref(&srv),
            &payload_s02e01_02,
            None,
            None,
            Some(&opts),
            None,
        )
        .await;
        assert_eq!(card4.resolution, "");
        assert_eq!(card4.media_source, "");
        assert_eq!(card4.video_codec, "");
        assert_eq!(card4.release_group, "");

        // Case 5: Single Episode with multi-version MediaSources (same 1080p HEVC, different groups)
        let payload_mv = serde_json::json!({
            "Event": "library.new",
            "Item": {
                "Id": "ep-mv-1",
                "SeriesId": "series-200",
                "Type": "Episode",
                "SeriesName": "Fate strange Fake",
                "ParentIndexNumber": 1,
                "IndexNumber": 1
            }
        });
        let card5 = enrich_emby_media_card_with_options(
            &dispatcher,
            std::slice::from_ref(&srv),
            &payload_mv,
            None,
            None,
            Some(&opts),
            None,
        )
        .await;
        assert_eq!(card5.resolution, "1080p");
        assert_eq!(card5.video_codec, "HEVC");
        assert_eq!(
            card5.release_group, "",
            "multi-version episode with different groups must hide release_group"
        );
        assert!(
            card5.suppress_path_spec_fallback,
            "multi-version conflict must set suppress_path_spec_fallback so renderer will not resurrect item_path group"
        );

        // Case 6: /emby/Items?ParentId returns empty -> falls back to /emby/Shows/{id}/Episodes
        *mock_episodes.lock().await = Vec::new();
        let payload_fallback = serde_json::json!({
            "Event": "library.new",
            "Description": "S01E11 - 第11集",
            "Item": {
                "Id": "series-fallback",
                "Type": "Series",
                "Name": "被流放的开挂魔术师讴歌随心所欲第二人生",
                "Path": "/mnt2/strm/pilipili/新番连载/被流放"
            }
        });
        let card6 = enrich_emby_media_card_with_options(
            &dispatcher,
            std::slice::from_ref(&srv),
            &payload_fallback,
            None,
            None,
            Some(&opts),
            None,
        )
        .await;
        assert_eq!(card6.episode_label, "S01 E11");
        assert_eq!(card6.resolution, "1080p");
        assert_eq!(card6.language, "简繁特效");
        assert_eq!(card6.release_group, "Crunchyroll@Nest");
        assert!(!card6.suppress_path_spec_fallback);

        server.abort();
    }

    #[tokio::test]
    async fn test_emby_season_non_contiguous_drilldown_and_hardening() {
        use super::*;
        use axum::{
            extract::{Query, State},
            http::Uri,
            routing::get,
            Json, Router,
        };
        use std::collections::HashMap;
        use std::sync::Arc;
        use tokio::sync::Mutex;

        type MockDrilldownState = (Arc<Mutex<Vec<serde_json::Value>>>, Arc<Mutex<Vec<String>>>);

        let mock_episodes: Arc<Mutex<Vec<serde_json::Value>>> = Arc::new(Mutex::new(Vec::new()));
        let shows_uris: Arc<Mutex<Vec<String>>> = Arc::new(Mutex::new(Vec::new()));
        let app = Router::new()
            .route(
                "/emby/Items",
                get(
                    |State((eps, _)): State<MockDrilldownState>,
                     Query(q): Query<HashMap<String, String>>| async move {
                        if q.contains_key("ParentId") {
                            let list = eps.lock().await.clone();
                            return Json(serde_json::json!({ "Items": list }));
                        }
                        Json(serde_json::json!({ "Items": [] }))
                    },
                ),
            )
            .route(
                "/emby/Shows/:series_id/Episodes",
                get(
                    |State((_, uris)): State<MockDrilldownState>, uri: Uri| async move {
                        uris.lock().await.push(uri.path().to_string());
                        Json(serde_json::json!({
                            "Items": [{
                                "Id": "ep-enc-1",
                                "Type": "Episode",
                                "ParentIndexNumber": 1,
                                "IndexNumber": 1,
                                "Path": "/mnt/anime/Show/Season 1/Show S01E01 1080p.WEB-DL.LoliHouse.strm"
                            }]
                        }))
                    },
                ),
            )
            .with_state((Arc::clone(&mock_episodes), Arc::clone(&shows_uris)));

        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr = listener.local_addr().unwrap();
        let server = tokio::spawn(async move {
            let _ = axum::serve(listener, app).await;
        });

        let dispatcher = IntegrationDispatcher::new().unwrap();
        let srv = EmbyServerConfig {
            id: "emby-season-hardening".into(),
            name: "MockEmby".into(),
            enabled: true,
            host: format!("http://{}", addr),
            public_host: String::new(),
            api_key: "secret".into(),
            time_delay: 1,
            refresh_on_strm: true,
            refresh_on_metadata: true,
            refresh_on_wash: true,
            sync_subtitles_via_strm_assistant: false,
            path_mappings: vec![],
        };
        let opts = EmbyCoverFetchOptions {
            poster_style: "none",
            tmdb_api_key: "",
            local_roots: &[],
            moviepilot: None,
            blocking_fs_semaphore: None,
            local_cover_timeout: None,
        };

        // Grouped Season webhook with non-contiguous S01E01 and S01E05 must record [1, 5],
        // format `S01 E01, E05`, and ignore E03's conflicting specs during drill-down.
        *mock_episodes.lock().await = vec![
            serde_json::json!({
                "Id": "ep-1",
                "Type": "Episode",
                "ParentIndexNumber": 1,
                "IndexNumber": 1,
                "Path": "/mnt/anime/Show/Season 1/Show S01E01 1080p.WEB-DL.LoliHouse.strm"
            }),
            serde_json::json!({
                "Id": "ep-3",
                "Type": "Episode",
                "ParentIndexNumber": 1,
                "IndexNumber": 3,
                "Path": "/mnt/anime/Show/Season 1/Show S01E03 2160p.BDRip.NC-Raws.strm"
            }),
            serde_json::json!({
                "Id": "ep-5",
                "Type": "Episode",
                "ParentIndexNumber": 1,
                "IndexNumber": 5,
                "Path": "/mnt/anime/Show/Season 1/Show S01E05 1080p.WEB-DL.LoliHouse.strm"
            }),
        ];
        let season_payload = serde_json::json!({
            "Event": "library.new",
            "Description": "S01E01 - First\nS01E05 - Fifth",
            "Item": {
                "Id": "season-100",
                "SeriesId": "series-100",
                "Type": "Season",
                "SeriesName": "葬送的芙莉莲",
                "IndexNumber": 1,
                "Path": "/mnt/anime/Show 4K/Season 1"
            }
        });
        let season_card = enrich_emby_media_card_with_options(
            &dispatcher,
            std::slice::from_ref(&srv),
            &season_payload,
            None,
            None,
            Some(&opts),
            None,
        )
        .await;
        assert_eq!(season_card.episode_numbers, vec![1, 5]);
        assert_eq!(season_card.episode_label, "S01 E01, E05");
        assert_eq!(season_card.resolution, "1080p");
        assert_eq!(season_card.media_source, "WEB-DL");
        assert_eq!(season_card.release_group, "LoliHouse");

        // Series container whose folder name includes a resolution token still drills down.
        let series_with_res_folder = serde_json::json!({
            "Event": "library.new",
            "Description": "S01E01 - First",
            "Item": {
                "Id": "series-res-folder",
                "Type": "Series",
                "Name": "Show",
                "Path": "/mnt/anime/Show 4K"
            }
        });
        let folder_card = enrich_emby_media_card_with_options(
            &dispatcher,
            std::slice::from_ref(&srv),
            &series_with_res_folder,
            None,
            None,
            Some(&opts),
            None,
        )
        .await;
        assert_eq!(folder_card.resolution, "1080p");
        assert_eq!(folder_card.release_group, "LoliHouse");

        // Season without SeriesId must NOT fall back to `/emby/Shows/{season_id}/Episodes`.
        *mock_episodes.lock().await = Vec::new();
        shows_uris.lock().await.clear();
        let season_no_series_id = serde_json::json!({
            "Event": "library.new",
            "Description": "S01E01 - First",
            "Item": {
                "Id": "season-only-id",
                "Type": "Season",
                "Name": "Season 1",
                "IndexNumber": 1,
                "Path": "/mnt/anime/Show/Season 1"
            }
        });
        let _ = enrich_emby_media_card_with_options(
            &dispatcher,
            std::slice::from_ref(&srv),
            &season_no_series_id,
            None,
            None,
            Some(&opts),
            None,
        )
        .await;
        assert!(
            shows_uris.lock().await.is_empty(),
            "Season item_id must never be sent to /emby/Shows/{{id}}/Episodes"
        );

        // Series fallback to `/emby/Shows/{id}/Episodes` must reject invalid series_lookup_id
        // without issuing outbound requests, while still allowing valid trimmed IDs.
        let series_invalid_id = serde_json::json!({
            "Event": "library.new",
            "Description": "S01E01 - First",
            "Item": {
                "Id": "series/a b#1",
                "Type": "Series",
                "Name": "Show",
                "Path": "/mnt/anime/Show"
            }
        });
        let rejected_card = enrich_emby_media_card_with_options(
            &dispatcher,
            std::slice::from_ref(&srv),
            &series_invalid_id,
            None,
            None,
            Some(&opts),
            None,
        )
        .await;
        assert!(
            shows_uris.lock().await.is_empty(),
            "Invalid series_lookup_id must not trigger /emby/Shows/{{id}}/Episodes"
        );
        assert!(rejected_card.resolution.is_empty());

        let series_valid_id = serde_json::json!({
            "Event": "library.new",
            "Description": "S01E01 - First",
            "Item": {
                "Id": " 550e8400-e29b-41d4-a716-446655440000 ",
                "Type": "Series",
                "Name": "Show",
                "Path": "/mnt/anime/Show"
            }
        });
        let valid_card = enrich_emby_media_card_with_options(
            &dispatcher,
            std::slice::from_ref(&srv),
            &series_valid_id,
            None,
            None,
            Some(&opts),
            None,
        )
        .await;
        let recorded_uris = shows_uris.lock().await.clone();
        assert_eq!(
            recorded_uris,
            vec!["/emby/Shows/550e8400-e29b-41d4-a716-446655440000/Episodes".to_string()]
        );
        assert_eq!(valid_card.resolution, "1080p");
        assert_eq!(valid_card.release_group, "LoliHouse");

        server.abort();
    }

    #[test]
    fn is_valid_emby_item_id_enforces_allowlist() {
        use super::is_valid_emby_item_id;

        assert!(is_valid_emby_item_id("12345"));
        assert!(is_valid_emby_item_id(
            "550e8400-e29b-41d4-a716-446655440000"
        ));
        assert!(is_valid_emby_item_id("deadbeef0123456789abcdef"));
        assert!(is_valid_emby_item_id("series_01-alpha"));
        assert!(is_valid_emby_item_id(" 12345 "));
        assert!(is_valid_emby_item_id(&"a".repeat(128)));

        for invalid in [
            "",
            "   ",
            "..",
            "../System/Info",
            "series/../other",
            "series/1",
            "series\\1",
            "123?api_key=leak",
            "123#frag",
            "series 1",
            "series\t1",
            "series\n1",
            "剧集1",
        ] {
            assert!(
                !is_valid_emby_item_id(invalid),
                "expected invalid Emby item ID to be rejected: {:?}",
                invalid
            );
        }
        assert!(!is_valid_emby_item_id(&"a".repeat(129)));
    }

    #[tokio::test]
    async fn enrich_emby_media_card_rejects_malformed_series_ids_without_outbound_requests() {
        use super::*;
        use axum::extract::State;
        use axum::http::Uri;
        use axum::routing::get;
        use axum::{Json, Router};
        use tokio::sync::Mutex;

        let unexpected_paths: Arc<Mutex<Vec<String>>> = Arc::new(Mutex::new(Vec::new()));
        let app = Router::new()
            .route(
                "/emby/Items",
                get(|| async { Json(serde_json::json!({ "Items": [] })) }),
            )
            .fallback(
                |State(paths): State<Arc<Mutex<Vec<String>>>>, uri: Uri| async move {
                    paths.lock().await.push(uri.to_string());
                    Json(serde_json::json!({ "Items": [] }))
                },
            )
            .with_state(Arc::clone(&unexpected_paths));

        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr = listener.local_addr().unwrap();
        let server = tokio::spawn(async move {
            let _ = axum::serve(listener, app).await;
        });

        let dispatcher = IntegrationDispatcher::new().unwrap();
        let srv = EmbyServerConfig {
            id: "emby-validate-series-id".into(),
            name: "MockEmby".into(),
            enabled: true,
            host: format!("http://{}", addr),
            public_host: String::new(),
            api_key: "secret".into(),
            time_delay: 1,
            refresh_on_strm: true,
            refresh_on_metadata: true,
            refresh_on_wash: true,
            sync_subtitles_via_strm_assistant: false,
            path_mappings: vec![],
        };
        let opts = EmbyCoverFetchOptions {
            poster_style: "none",
            tmdb_api_key: "",
            local_roots: &[],
            moviepilot: None,
            blocking_fs_semaphore: None,
            local_cover_timeout: None,
        };

        let overlong = "a".repeat(129);
        let malformed_ids = [
            "..",
            "../System/Info",
            "series/1",
            "series\\1",
            "series?foo=1",
            "series#frag",
            "series 1",
            overlong.as_str(),
        ];

        for bad_id in malformed_ids {
            let payload = serde_json::json!({
                "Event": "library.new",
                "Description": "S01E01 - First",
                "Item": {
                    "Id": bad_id,
                    "SeriesId": bad_id,
                    "Type": "Series",
                    "Name": "Show"
                }
            });
            let _ = enrich_emby_media_card_with_options(
                &dispatcher,
                std::slice::from_ref(&srv),
                &payload,
                None,
                None,
                Some(&opts),
                None,
            )
            .await;
        }

        assert!(
            unexpected_paths.lock().await.is_empty(),
            "Malformed series/item IDs must not trigger outbound path-interpolated requests, got: {:?}",
            *unexpected_paths.lock().await
        );

        server.abort();
    }

    #[tokio::test]
    async fn force_refresh_single_server_skips_invalid_item_ids() {
        use super::*;
        use axum::extract::State;
        use axum::http::{StatusCode, Uri};
        use axum::routing::{get, post};
        use axum::{Json, Router};
        use tokio::sync::Mutex;

        let refresh_paths: Arc<Mutex<Vec<String>>> = Arc::new(Mutex::new(Vec::new()));
        let overlong = "x".repeat(129);
        let items_payload = serde_json::json!({
            "Items": [
                { "Id": " 12345 " },
                { "Id": ".." },
                { "Id": "../System/Info" },
                { "Id": "bad/id" },
                { "Id": "bad\\id" },
                { "Id": "bad?q=1" },
                { "Id": "bad#frag" },
                { "Id": "bad id" },
                { "Id": overlong },
                { "Id": "a1b2c3d4-5678-90ab-cdef-1234567890ab" }
            ]
        });

        let app = Router::new()
            .route(
                "/emby/Items",
                get({
                    let payload = items_payload.clone();
                    move || {
                        let payload = payload.clone();
                        async move { Json(payload) }
                    }
                }),
            )
            .fallback(post(
                |State(paths): State<Arc<Mutex<Vec<String>>>>, uri: Uri| async move {
                    paths.lock().await.push(uri.path().to_string());
                    StatusCode::NO_CONTENT
                },
            ))
            .with_state(Arc::clone(&refresh_paths));

        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr = listener.local_addr().unwrap();
        let server = tokio::spawn(async move {
            let _ = axum::serve(listener, app).await;
        });

        let dispatcher = IntegrationDispatcher::new().unwrap();
        let srv = EmbyServerConfig {
            id: "emby-refresh-validate".into(),
            name: "MockEmby".into(),
            enabled: true,
            host: format!("http://{}", addr),
            public_host: String::new(),
            api_key: "secret".into(),
            time_delay: 1,
            refresh_on_strm: true,
            refresh_on_metadata: true,
            refresh_on_wash: true,
            sync_subtitles_via_strm_assistant: false,
            path_mappings: vec![],
        };

        let opts = EmbyManualRefreshOptions {
            replace_all_metadata: true,
            replace_all_images: false,
            sync_external_subtitles: false,
            extract_missing_media_info: false,
        };
        let summary = force_refresh_single_server(
            &dispatcher,
            &srv,
            "/mnt/anime/Show",
            "/mnt/anime/Show",
            opts,
        )
        .await
        .expect("refresh should succeed for valid IDs");
        assert!(summary.contains("12345"));
        assert!(summary.contains("a1b2c3d4-5678-90ab-cdef-1234567890ab"));

        let recorded = refresh_paths.lock().await.clone();
        assert_eq!(
            recorded,
            vec![
                "/emby/Items/12345/Refresh".to_string(),
                "/emby/Items/a1b2c3d4-5678-90ab-cdef-1234567890ab/Refresh".to_string(),
            ]
        );

        server.abort();
    }

    #[test]
    fn test_extract_media_specs_detects_combined_simplified_and_traditional_subtitles() {
        let combined_zh = serde_json::json!({
            "MediaSources": [{
                "MediaStreams": [
                    { "Type": "Subtitle", "Language": "chi", "DisplayTitle": "简繁双语 (ASS)" },
                    { "Type": "Audio", "Language": "jpn", "Codec": "aac" }
                ]
            }]
        });
        assert_eq!(
            super::extract_media_specs_from_emby_item(&combined_zh).language,
            "简繁字幕"
        );

        let combined_code = serde_json::json!({
            "MediaStreams": [
                { "Type": "Subtitle", "Language": "chi", "DisplayTitle": "CHS&CHT" }
            ]
        });
        assert_eq!(
            super::extract_media_specs_from_emby_item(&combined_code).language,
            "简繁字幕"
        );

        let generic_chi = serde_json::json!({
            "MediaStreams": [
                { "Type": "Subtitle", "Language": "chi", "DisplayTitle": "Chinese" }
            ]
        });
        assert_eq!(
            super::extract_media_specs_from_emby_item(&generic_chi).language,
            "简中字幕"
        );

        let traditional_only = serde_json::json!({
            "MediaStreams": [
                { "Type": "Subtitle", "Language": "chi", "DisplayTitle": "繁體中文 (CHT)" }
            ]
        });
        assert_eq!(
            super::extract_media_specs_from_emby_item(&traditional_only).language,
            "繁中字幕"
        );

        let audio_fallback = serde_json::json!({
            "MediaStreams": [
                { "Type": "Subtitle", "Language": "eng", "DisplayTitle": "English" },
                { "Type": "Audio", "Language": "jpn", "Codec": "flac" }
            ]
        });
        assert_eq!(
            super::extract_media_specs_from_emby_item(&audio_fallback).language,
            "日语"
        );
    }
}
