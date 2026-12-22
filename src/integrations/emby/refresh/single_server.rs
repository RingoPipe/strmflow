use crate::models::EmbyServerConfig;
use crate::outbound::truncate_body_for_log;
use anyhow::{bail, Result};
use futures::stream::{self, StreamExt};
use serde_json::json;

use super::super::super::http::{
    drain_and_discard, outcome_for_body_error, read_bounded_json, read_bounded_text,
    IntegrationOutcome, MAX_CONTROL_RESPONSE_BYTES, MAX_DRAIN_BYTES, MAX_JSON_RESPONSE_BYTES,
};
use super::super::super::IntegrationDispatcher;
use super::super::client::{EmbyClient, EMBY_ITEMS_QUERY_TIMEOUT, EMBY_POST_TIMEOUT};
use super::super::library::is_valid_emby_item_id;
use super::super::subtitles::{
    resolve_video_targets_for_emby_path, run_strm_assistant_subtitle_batch,
};
use super::manual::EmbyManualRefreshOptions;
use super::MAX_CONCURRENT_EMBY_ITEM_REFRESHES;

pub(in crate::integrations::emby) async fn force_refresh_single_server(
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
        let item_ids = query_item_ids_by_path(&client, emby_path).await?;
        let native_msg = if item_ids.is_empty() {
            None
        } else {
            refresh_emby_items(&client, &srv.name, emby_path, item_ids, opts).await?
        };
        if let Some(msg) = native_msg {
            parts.push(msg);
        } else {
            parts.push(trigger_media_updated_fallback(&client, &srv.name, emby_path).await?);
        }
    }

    if opts.sync_external_subtitles || opts.extract_missing_media_info {
        parts.push(
            run_manual_subtitle_sync(
                &client,
                srv,
                raw_target_path,
                emby_path,
                opts.extract_missing_media_info,
            )
            .await,
        );
    }

    Ok(parts.join("；"))
}

async fn query_item_ids_by_path(client: &EmbyClient<'_>, emby_path: &str) -> Result<Vec<String>> {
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

    if !resp.status().is_success() {
        drain_and_discard(resp, MAX_DRAIN_BYTES).await;
        return Ok(Vec::new());
    }

    match read_bounded_json::<serde_json::Value>(resp, MAX_JSON_RESPONSE_BYTES).await {
        Ok(v) => {
            if let Some(m) = pending.take() {
                m.record(IntegrationOutcome::Success);
            }
            let item_ids = v
                .get("Items")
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
                .collect();
            Ok(item_ids)
        }
        Err(err) => {
            if let Some(m) = pending.take() {
                m.record(outcome_for_body_error(&err));
            }
            Ok(Vec::new())
        }
    }
}

async fn refresh_emby_items(
    client: &EmbyClient<'_>,
    server_name: &str,
    emby_path: &str,
    item_ids: Vec<String>,
    opts: EmbyManualRefreshOptions,
) -> Result<Option<String>> {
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
            let res = client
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
            Ok(status) => failed_items.push(format!("{}(HTTP {})", id, status.as_u16())),
            Err(e) => failed_items.push(format!("{}({})", id, e)),
        }
    }

    if !refreshed_ids.is_empty() {
        let msg = if failed_items.is_empty() {
            format!(
                "Emby [{}] 深度刷新成功 ItemId=[{}] 路径='{}'",
                server_name,
                refreshed_ids.join(","),
                emby_path
            )
        } else {
            format!(
                "Emby [{}] 深度刷新部分成功 ItemId=[{}] 失败=[{}] 路径='{}'",
                server_name,
                refreshed_ids.join(","),
                failed_items.join(","),
                emby_path
            )
        };
        Ok(Some(msg))
    } else if !failed_items.is_empty() {
        bail!(
            "Emby [{}] 深度刷新全部失败 [{}]",
            server_name,
            failed_items.join(",")
        );
    } else {
        Ok(None)
    }
}

async fn trigger_media_updated_fallback(
    client: &EmbyClient<'_>,
    server_name: &str,
    emby_path: &str,
) -> Result<String> {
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
            server_name = %server_name,
            status = status.as_u16(),
            body_snippet = %truncate_body_for_log(&body, 256),
            "Emby /Library/Media/Updated returned non-success status"
        );
        bail!("Emby [{}] 刷新失败 (HTTP {})", server_name, status.as_u16());
    }
    drain_and_discard(r, MAX_DRAIN_BYTES).await;
    if let Some(m) = update_pending {
        m.record(IntegrationOutcome::Success);
    }
    Ok(format!(
        "Emby [{}] 已通过 /Library/Media/Updated 触发局部扫描 '{}'",
        server_name, emby_path
    ))
}

async fn run_manual_subtitle_sync(
    client: &EmbyClient<'_>,
    srv: &EmbyServerConfig,
    raw_target_path: &str,
    emby_path: &str,
    extract_missing_media_info: bool,
) -> String {
    let targets =
        resolve_video_targets_for_emby_path(client, srv, raw_target_path, emby_path).await;
    if targets.is_empty() {
        return format!(
            "Emby [{}] 神医外挂字幕同步：路径 '{}' 下未匹配到已入库视频条目",
            srv.name, emby_path
        );
    }
    let summary =
        run_strm_assistant_subtitle_batch(client, targets, extract_missing_media_info).await;
    if summary.unsupported_404 {
        return format!(
            "Emby [{}] 未检测到神医 SyncMediaInfo 接口 (404)，请确认 Emby 已安装神医助手",
            srv.name
        );
    }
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
    format!("Emby [{}] 神医精准同步完成：{}", srv.name, detail)
}
