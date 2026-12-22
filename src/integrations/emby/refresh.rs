use crate::models::{DownstreamChangeEvent, EmbyServerConfig};
use crate::outbound::truncate_body_for_log;
use crate::path_utils::parent_slash_path;
use anyhow::{bail, Result};
use futures::stream::{self, StreamExt};
use serde_json::json;
use std::collections::HashSet;
use std::time::Duration;

use super::super::events::{optimize_deep_refresh_paths, optimize_downstream_events};
use super::super::http::{
    drain_and_discard, outcome_for_body_error, read_bounded_json, read_bounded_text,
    IntegrationOutcome, MAX_CONTROL_RESPONSE_BYTES, MAX_DRAIN_BYTES, MAX_JSON_RESPONSE_BYTES,
};
use super::super::mapping::apply_prefix_rules;
use super::super::IntegrationDispatcher;
use super::client::{
    EmbyClient, EMBY_ITEMS_QUERY_TIMEOUT, EMBY_POST_TIMEOUT, MAX_CONCURRENT_EMBY_SERVERS,
};
use super::library::is_valid_emby_item_id;
use super::subtitles::{
    is_external_subtitle_path, resolve_video_targets_for_emby_path,
    run_strm_assistant_subtitle_batch, sync_external_subtitles_for_events,
};

const MAX_CONCURRENT_EMBY_DEEP_REFRESHES: usize = 4;
pub(super) const MAX_CONCURRENT_EMBY_ITEM_REFRESHES: usize = 4;

#[derive(Debug, Clone, Copy, Default)]
pub struct EmbyManualRefreshOptions {
    pub replace_all_metadata: bool,
    pub replace_all_images: bool,
    pub sync_external_subtitles: bool,
    pub extract_missing_media_info: bool,
}

struct ServerChangeJob {
    srv: EmbyServerConfig,
    updates: Vec<serde_json::Value>,
    optimized_deep: Vec<String>,
    subtitle_events: Vec<(String, bool)>,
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

pub(in crate::integrations) async fn notify_emby_changes(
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

pub(in crate::integrations) async fn notify_emby_changes_preoptimized(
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

pub(in crate::integrations) async fn manual_force_refresh_emby(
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

pub(in crate::integrations) async fn manual_force_refresh_emby_report(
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

pub(in crate::integrations) async fn manual_force_refresh_emby_with_options(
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

pub(super) async fn force_refresh_single_server(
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
