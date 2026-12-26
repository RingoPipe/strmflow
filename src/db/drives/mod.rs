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

#[derive(Debug, Clone)]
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

#[derive(Debug, Clone, Default)]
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
