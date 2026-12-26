use anyhow::{bail, Result};
use futures::stream::{self, StreamExt};
use serde_json::json;

use super::super::super::http::{
    drain_and_discard, outcome_for_body_error, read_bounded_json, IntegrationOutcome,
    MAX_DRAIN_BYTES, MAX_JSON_RESPONSE_BYTES,
};
use super::super::client::{EmbyClient, EMBY_SYNC_MEDIA_INFO_TIMEOUT};
use super::super::refresh::MAX_CONCURRENT_EMBY_ITEM_REFRESHES;
use super::targets::EmbyVideoTarget;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum StrmAssistantSyncOutcome {
    UpdatedSubtitles,
    ExtractedMediaInfo,
    SkippedNoMediaInfo,
    SkippedUnsupportedDialect,
    Unsupported404,
}

#[derive(Debug, Default)]
pub(in crate::integrations::emby) struct SubtitleBatchSummary {
    pub(in crate::integrations::emby) updated: usize,
    pub(in crate::integrations::emby) extracted: usize,
    pub(in crate::integrations::emby) skipped_no_media: usize,
    pub(in crate::integrations::emby) errors: usize,
    pub(in crate::integrations::emby) unsupported_404: bool,
    pub(in crate::integrations::emby) unsupported_dialect: bool,
}

pub(super) async fn sync_single_item_via_strm_assistant(
    client: &EmbyClient<'_>,
    item_id: &str,
    has_media_streams: bool,
    extract_missing_media_info: bool,
) -> Result<StrmAssistantSyncOutcome> {
    if client.is_jellyfin() {
        tracing::info!(
            server_id = %client.server_id,
            item_id = %item_id,
            "Skipping StrmAssistant SyncMediaInfo subtitle sync on Jellyfin server (Emby-only plugin API)"
        );
        return Ok(StrmAssistantSyncOutcome::SkippedUnsupportedDialect);
    }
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

pub(in crate::integrations::emby) async fn run_strm_assistant_subtitle_batch(
    client: &EmbyClient<'_>,
    targets: Vec<EmbyVideoTarget>,
    extract_missing_media_info: bool,
) -> SubtitleBatchSummary {
    if client.is_jellyfin() {
        tracing::info!(
            server_id = %client.server_id,
            target_count = targets.len(),
            "Skipping StrmAssistant SyncMediaInfo batch on Jellyfin server (Emby-only plugin API)"
        );
        return SubtitleBatchSummary {
            unsupported_dialect: true,
            ..Default::default()
        };
    }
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
            Ok(StrmAssistantSyncOutcome::SkippedUnsupportedDialect) => {
                summary.unsupported_dialect = true
            }
            Ok(StrmAssistantSyncOutcome::Unsupported404) => summary.unsupported_404 = true,
            Err(_) => summary.errors += 1,
        }
    }
    summary
}
