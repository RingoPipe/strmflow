use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};

fn default_pull_concurrency_mode() -> String {
    "auto".to_string()
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct DriveRecord {
    pub drive_id: String,
    pub account_id: String,
    #[serde(default)]
    pub watch_account_id: String, // Optional dedicated account (e.g. non-expiring SA) for Push Watch & incremental sync; empty = fallback to account_id
    #[serde(default)]
    pub pool_id: String,
    #[serde(default = "default_pull_concurrency_mode")]
    pub pull_concurrency_mode: String, // "auto" | "manual"
    #[serde(default)]
    pub pull_concurrency: usize, // auto: 0 = uncalibrated, >0 = calibrated locked; manual: >=1 user stream count
    #[serde(default)]
    pub pull_stream_cap: usize, // 0 = use empirically recommended cap by carrier size & projects; >0 = user cap override
    #[serde(default)]
    pub pull_calibrated_at: Option<DateTime<Utc>>,
    pub drive_name: String,
    #[serde(default)]
    pub remark: String,
    pub is_team_drive: bool,
    pub start_page_token: String,
    pub watch_channel_id: String,
    pub watch_resource_id: String,
    pub watch_expiration: Option<i64>,
    pub total_nodes: i64,
    pub last_full_sync_at: Option<DateTime<Utc>>,
    pub last_inc_sync_at: Option<DateTime<Utc>>,
}

impl DriveRecord {
    /// Returns the dedicated Watch/incremental account ID if configured, otherwise falls back to `account_id`.
    pub fn effective_watch_account_id(&self) -> &str {
        let w = self.watch_account_id.trim();
        if !w.is_empty() {
            w
        } else {
            self.account_id.as_str()
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct CloudNode {
    pub id: String,
    pub drive_id: String,
    pub parent_id: String,
    pub name: String,
    pub mime_type: String,
    pub is_dir: bool,
    pub size: i64,
    pub md5_checksum: String,
    pub modified_time: i64,
    pub shortcut_target_id: String,
    pub shortcut_target_mime: String,
    pub trashed: bool,
}
