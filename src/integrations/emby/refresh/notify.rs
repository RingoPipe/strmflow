use crate::models::{DownstreamChangeEvent, EmbyServerConfig};
use futures::stream::{self, StreamExt};
use serde_json::json;
use std::time::Duration;

use super::super::super::events::optimize_downstream_events;
use super::super::super::http::{
    drain_and_discard, CancelSignal, IntegrationOutcome, MAX_DRAIN_BYTES,
};
use super::super::super::IntegrationDispatcher;
use super::super::client::{EmbyClient, EMBY_POST_TIMEOUT, MAX_CONCURRENT_EMBY_SERVERS};
use super::super::subtitles::sync_external_subtitles_for_events;
use super::jobs::{build_server_change_job, has_subtitle_sync_targets, ServerChangeJob};
use super::manual::EmbyManualRefreshOptions;
use super::single_server::force_refresh_single_server;

const MAX_CONCURRENT_EMBY_DEEP_REFRESHES: usize = 4;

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
    if optimized.is_empty() && !has_subtitle_sync_targets(servers, raw_events) {
        return Vec::new();
    }

    let server_jobs: Vec<_> = servers
        .iter()
        .filter(|s| s.enabled && !s.host.trim().is_empty() && !s.api_key.trim().is_empty())
        .filter_map(|srv| build_server_change_job(srv, optimized, raw_events, protected_roots))
        .collect();
    let raw_event_count = raw_events.len();
    tracing::debug!(
        raw_events = raw_event_count,
        optimized_events = optimized.len(),
        matched_servers = server_jobs.len(),
        "准备向 Emby 服务器分发媒体库变更通知"
    );
    let mut per_server_logs: Vec<(usize, Vec<String>)> =
        stream::iter(server_jobs.into_iter().enumerate())
            .map(|(srv_idx, job)| async move {
                let srv_logs = dispatch_server_change_job(dispatcher, job, raw_event_count).await;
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

async fn dispatch_server_change_job(
    dispatcher: &IntegrationDispatcher,
    job: ServerChangeJob,
    raw_event_count: usize,
) -> Vec<String> {
    let ServerChangeJob {
        srv,
        updates,
        optimized_deep,
        subtitle_events,
    } = job;
    let mut srv_logs = Vec::new();
    let mut cancel = CancelSignal::from_dispatcher(dispatcher, None);
    if cancel.is_cancelled() {
        return srv_logs;
    }
    if srv.time_delay > 0
        && !cancel
            .sleep_cancellable(Duration::from_secs(srv.time_delay.min(60)))
            .await
    {
        return srv_logs;
    }
    let client = EmbyClient::from_server(dispatcher, &srv);
    if !updates.is_empty() {
        if let Err(e) = client.validated_url("/emby/Library/Media/Updated") {
            srv_logs.push(format!("Emby [{}] URL 校验失败: {}", srv.name, e));
            return srv_logs;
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
                            refresh_mode: None,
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
    srv_logs
}
