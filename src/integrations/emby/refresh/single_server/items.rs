use anyhow::{bail, Result};
use futures::stream::{self, StreamExt};

use super::super::manual::{EmbyManualRefreshMode, EmbyManualRefreshOptions};
use super::super::MAX_CONCURRENT_EMBY_ITEM_REFRESHES;
use crate::integrations::emby::client::{EmbyClient, EMBY_POST_TIMEOUT};
use crate::integrations::http::{drain_and_discard, IntegrationOutcome, MAX_DRAIN_BYTES};

pub(super) async fn refresh_emby_items(
    client: &EmbyClient<'_>,
    server_name: &str,
    emby_path: &str,
    item_ids: Vec<String>,
    opts: EmbyManualRefreshOptions,
) -> Result<Option<String>> {
    let is_scan_files = opts.effective_mode() == EmbyManualRefreshMode::ScanFiles;
    let (meta_mode, img_mode, meta_flag, img_flag, action_label) = if is_scan_files {
        ("Default", "Default", "false", "false", "扫描媒体库文件")
    } else {
        (
            "FullRefresh",
            "FullRefresh",
            if opts.replace_all_metadata {
                "true"
            } else {
                "false"
            },
            if opts.replace_all_images {
                "true"
            } else {
                "false"
            },
            "深度刷新",
        )
    };
    let outcomes: Vec<(String, Result<reqwest::StatusCode>)> = stream::iter(item_ids)
        .map(|id| async move {
            let path = format!("/emby/Items/{}/Refresh", id);
            let res = client
                .post_empty(
                    &path,
                    &[
                        ("Recursive", "true"),
                        ("MetadataRefreshMode", meta_mode),
                        ("ImageRefreshMode", img_mode),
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
                "Emby [{}] {}成功 ItemId=[{}] 路径='{}'",
                server_name,
                action_label,
                refreshed_ids.join(","),
                emby_path
            )
        } else {
            format!(
                "Emby [{}] {}部分成功 ItemId=[{}] 失败=[{}] 路径='{}'",
                server_name,
                action_label,
                refreshed_ids.join(","),
                failed_items.join(","),
                emby_path
            )
        };
        Ok(Some(msg))
    } else if !failed_items.is_empty() {
        bail!(
            "Emby [{}] {}全部失败 [{}]",
            server_name,
            action_label,
            failed_items.join(",")
        );
    } else {
        Ok(None)
    }
}
