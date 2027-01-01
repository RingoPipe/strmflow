#![warn(clippy::too_many_lines)]

mod async_api;
mod delete;
mod mutations;
mod queries;
mod tree;
mod watch;

#[cfg(test)]
#[allow(clippy::too_many_lines)]
mod tests;

use crate::models::{CloudProviderType, GoogleAccount};

#[derive(Clone)]
pub struct DriveMetadataUpsert {
    pub drive_id: String,
    pub account_id: String,
    pub watch_account_id: String,
    pub pool_id: String,
    pub drive_name: String,
    pub remark: String,
    pub is_team_drive: bool,
    pub provider_type: CloudProviderType,
    pub provider_config_json: String,
}

impl std::fmt::Debug for DriveMetadataUpsert {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("DriveMetadataUpsert")
            .field("drive_id", &self.drive_id)
            .field("account_id", &self.account_id)
            .field("watch_account_id", &self.watch_account_id)
            .field("pool_id", &self.pool_id)
            .field("drive_name", &self.drive_name)
            .field("remark", &self.remark)
            .field("is_team_drive", &self.is_team_drive)
            .field("provider_type", &self.provider_type)
            .field(
                "provider_config_json",
                &redact_provider_config_debug(&self.provider_config_json),
            )
            .finish()
    }
}

#[derive(Clone, Default)]
pub struct DriveSettingsUpdate {
    pub account_id: Option<String>,
    pub watch_account_id: Option<String>,
    pub pool_id: Option<String>,
    pub pull_concurrency_mode: Option<String>,
    pub pull_concurrency: Option<usize>,
    pub pull_stream_cap: Option<usize>,
    pub drive_name: Option<String>,
    pub remark: String,
    pub provider_type: Option<CloudProviderType>,
    pub provider_config_json: Option<String>,
}

impl std::fmt::Debug for DriveSettingsUpdate {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("DriveSettingsUpdate")
            .field("account_id", &self.account_id)
            .field("watch_account_id", &self.watch_account_id)
            .field("pool_id", &self.pool_id)
            .field("pull_concurrency_mode", &self.pull_concurrency_mode)
            .field("pull_concurrency", &self.pull_concurrency)
            .field("pull_stream_cap", &self.pull_stream_cap)
            .field("drive_name", &self.drive_name)
            .field("remark", &self.remark)
            .field("provider_type", &self.provider_type)
            .field(
                "provider_config_json",
                &self
                    .provider_config_json
                    .as_deref()
                    .map(redact_provider_config_debug),
            )
            .finish()
    }
}

fn redact_provider_config_debug(raw: &str) -> &'static str {
    let trimmed = raw.trim();
    if trimmed.is_empty() || trimmed == "{}" {
        "{}"
    } else {
        "[REDACTED]"
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ClearedWatchChannel {
    pub account_id: String,
    pub channel_id: String,
    pub resource_id: String,
}

#[derive(Debug, Clone)]
pub struct ClearedWatchTarget {
    pub drive_id: String,
    pub watch: ClearedWatchChannel,
    pub account: Option<GoogleAccount>,
}

#[derive(Debug, Clone, Default)]
pub struct DeleteDriveOutcome {
    pub drive_name: Option<String>,
    pub cleared_watch: Option<ClearedWatchTarget>,
    pub deleted_task_names: Vec<String>,
}

#[derive(Debug, Clone)]
pub struct DriveSettingsUpdateOutcome {
    pub drive: crate::models::DriveRecord,
    pub cleared_watch: Option<ClearedWatchChannel>,
    pub old_account_id: String,
    pub old_watch_account_id: String,
    pub old_drive_name: String,
}

#[derive(Debug, Clone)]
pub struct ClearWatchChannelOutcome {
    pub drive: crate::models::DriveRecord,
    pub cleared_watch: Option<ClearedWatchChannel>,
}

#[derive(Debug, Clone)]
pub struct WatchChannelCas {
    pub drive_id: String,
    pub expected_channel_id: String,
    pub expected_resource_id: String,
    pub expected_watch_account_id: String,
    pub new_channel_id: String,
    pub new_resource_id: String,
    pub new_expiration: Option<i64>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DriveWatchSnapshot {
    pub drive_id: String,
    pub drive_name: String,
    pub watch_channel_id: String,
    pub watch_expiration: Option<i64>,
}
