use crate::models::EmbyServerConfig;
use anyhow::{bail, Result};
use futures::stream::{self, StreamExt};
use serde::{Deserialize, Serialize};

use super::super::super::mapping::apply_prefix_rules;
use super::super::super::IntegrationDispatcher;
use super::super::client::MAX_CONCURRENT_EMBY_SERVERS;
use super::single_server::force_refresh_single_server;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum EmbyManualRefreshMode {
    ScanFiles,
    RefreshMetadata,
    SubtitlesOnly,
}

#[derive(Debug, Clone, Copy, Default)]
pub struct EmbyManualRefreshOptions {
    pub refresh_mode: Option<EmbyManualRefreshMode>,
    pub replace_all_metadata: bool,
    pub replace_all_images: bool,
    pub sync_external_subtitles: bool,
    pub extract_missing_media_info: bool,
}

impl EmbyManualRefreshOptions {
    pub fn effective_mode(self) -> EmbyManualRefreshMode {
        if let Some(mode) = self.refresh_mode {
            return mode;
        }
        if self.replace_all_metadata || self.replace_all_images {
            EmbyManualRefreshMode::RefreshMetadata
        } else if self.sync_external_subtitles || self.extract_missing_media_info {
            EmbyManualRefreshMode::SubtitlesOnly
        } else {
            EmbyManualRefreshMode::ScanFiles
        }
    }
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
            refresh_mode: None,
            replace_all_metadata,
            replace_all_images,
            sync_external_subtitles: false,
            extract_missing_media_info: false,
        },
    )
    .await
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
