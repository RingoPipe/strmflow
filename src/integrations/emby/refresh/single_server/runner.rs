use anyhow::Result;

use super::super::manual::EmbyManualRefreshOptions;
use super::fallback::trigger_media_updated_fallback;
use super::items::refresh_emby_items;
use super::query::query_item_ids_by_path;
use super::subtitles::run_manual_subtitle_sync;
use crate::integrations::emby::client::EmbyClient;
use crate::integrations::IntegrationDispatcher;
use crate::models::EmbyServerConfig;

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
