use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum DuplicateStrmPolicy {
    #[default]
    Skip,
    ForceGenerate,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct DuplicateStrmConflict {
    pub rel_path: String,
    /// "duplicate_dir" | "duplicate_file"
    pub conflict_kind: String,
    pub conflict_target: String,
    pub duplicate_count: usize,
    pub skipped: bool,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize, PartialEq, Eq)]
#[serde(default)]
pub struct OversizedMetaSummary {
    pub rel_path: String,
    pub file_size: i64,
    pub limit_mb: u64,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct SyncExecutionStats {
    pub task_id: String,
    pub task_name: String,
    pub mode: String,
    pub dry_run: bool,
    pub duration_ms: u128,
    pub strm_created: usize,
    pub strm_updated: usize,
    pub strm_deleted: usize,
    pub folders_fast_deleted: usize,
    pub meta_downloaded: usize,
    pub meta_uploaded: usize,
    pub meta_deleted_or_gc: usize,
    #[serde(default)]
    pub meta_oversize_skipped: usize,
    pub duplicate_siblings_spared: usize,
    pub wash_upgrades_refreshed: usize,
    pub circuit_breaker_triggered: bool,
    pub pending_approval_id: Option<String>,
    #[serde(default)]
    pub duplicate_conflicts_skipped: usize,
    #[serde(default)]
    pub duplicate_conflicts: Vec<DuplicateStrmConflict>,
    #[serde(default)]
    pub oversized_meta_items: Vec<OversizedMetaSummary>,
    #[serde(default)]
    pub sample_actions: Vec<String>,
    #[serde(default)]
    pub errors: Vec<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct DownstreamChangeEvent {
    pub action: String,
    pub media_kind: String,
    pub is_dir: bool,
    pub cloud_rel_path: String,
    pub local_path: String,
    pub file_size: i64,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct RealtimeLogEvent {
    pub id: u64,
    pub timestamp: DateTime<Utc>,
    pub level: String,
    pub scope: String,
    pub message: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ActiveJob {
    pub id: String,
    /// "task_sync" | "tree_pull" | "drive_inc" | "drive_dedupe" | "workflow"
    pub kind: String,
    pub target_id: String,
    pub target_name: String,
    pub action_label: String,
    pub phase: String,
    pub processed: usize,
    pub total: Option<usize>,
    pub started_at: DateTime<Utc>,
    #[serde(default)]
    pub elapsed_seconds: u64,
    /// "running" | "paused" | "cancelling"
    #[serde(default = "default_job_state")]
    pub state: String,
    #[serde(default)]
    pub can_pause: bool,
    #[serde(default)]
    pub can_cancel: bool,
}

fn default_job_state() -> String {
    "running".to_string()
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct TaskRunStartResponse {
    pub started: bool,
    pub job_id: String,
    pub message: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct TaskRunJobOutcome {
    pub job_id: String,
    pub task_id: String,
    pub task_name: String,
    /// "running" | "completed" | "failed"
    pub status: String,
    pub stats: Option<SyncExecutionStats>,
    pub error: Option<String>,
    pub finished_at: Option<DateTime<Utc>>,
}
