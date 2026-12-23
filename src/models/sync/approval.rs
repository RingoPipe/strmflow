use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ApprovalBatchKind {
    OversizedMeta,
    MediaMigration,
    #[default]
    DeleteCircuitBreaker,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize, PartialEq, Eq)]
#[serde(default)]
pub struct PendingOversizedMetaItem {
    pub item_key: String,
    #[serde(default)]
    pub drive_id: String,
    #[serde(default)]
    pub file_id: String,
    pub rel_path: String,
    #[serde(default)]
    pub full_cloud_path: String,
    pub dst_path: String,
    #[serde(default)]
    pub local_mount_root: String,
    #[serde(default)]
    pub use_local_mount: bool,
    pub file_size: i64,
    pub limit_mb: u64,
}

pub fn format_oversized_meta_reason(count: usize, total_bytes: i64, limit_mb: u64) -> String {
    let mb = total_bytes.max(0) as f64 / (1024.0 * 1024.0);
    let size_label = if mb >= 1024.0 {
        format!("{:.2} GB", mb / 1024.0)
    } else {
        format!("{:.1} MB", mb)
    };
    format!(
        "发现 {} 个超过 {} MB 上限的元数据文件（合计 {}），已跳过下载，可按需勾选拉取或忽略",
        count, limit_mb, size_label
    )
}

#[derive(Debug, Clone, Default, Serialize, Deserialize, PartialEq)]
#[serde(default)]
pub struct CircuitBreakerMeta {
    /// "count" | "ratio" | "wipeout"
    #[serde(default)]
    pub rule: String,
    /// Optional origin tag such as "emby_webhook"
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub source: Option<String>,
    #[serde(default)]
    pub current_net_deletes: usize,
    #[serde(default)]
    pub recent_net_deletes: usize,
    #[serde(default)]
    pub window_minutes: u16,
    #[serde(default)]
    pub threshold_count: usize,
    #[serde(default)]
    pub threshold_ratio: f64,
    #[serde(default)]
    pub total_existing_strms: usize,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct PendingApprovalBatch {
    pub id: String,
    #[serde(default)]
    pub kind: ApprovalBatchKind,
    pub task_id: String,
    pub task_name: String,
    pub created_at: DateTime<Utc>,
    pub reason: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub breaker_meta: Option<CircuitBreakerMeta>,
    #[serde(default)]
    pub delete_strm_paths: Vec<String>,
    #[serde(default)]
    pub delete_folder_paths: Vec<String>,
    #[serde(default)]
    pub delete_meta_paths: Vec<String>,
    #[serde(default)]
    pub oversized_meta_items: Vec<PendingOversizedMetaItem>,
    #[serde(default)]
    pub media_migration_items: Vec<super::PendingMediaMigrationItem>,
}
