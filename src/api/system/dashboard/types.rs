use crate::engine::{MountProbeStatus, WatchHealthSummary};
use crate::models::{ActiveJob, SyncExecutionStats};
use serde::{Deserialize, Serialize};

#[derive(Serialize)]
pub(in crate::api::system) struct OverviewResp {
    pub(super) total_accounts: usize,
    pub(super) total_drives: usize,
    pub(super) total_indexed_nodes: i64,
    pub(super) total_tasks: usize,
    pub(super) enabled_tasks: usize,
    pub(super) active_watches: usize,
    pub(super) pending_approvals: usize,
    pub(super) today_completed_tasks: usize,
    pub(super) history_completed_tasks: usize,
    pub(super) uptime_seconds: u64,
    pub(super) uptime_display: String,
    pub(super) recent_history: Vec<(String, SyncExecutionStats)>,
    pub(super) active_jobs: Vec<ActiveJob>,
    pub(super) failed_mounts: Vec<MountProbeStatus>,
    pub(super) watch_alerts: Vec<WatchHealthSummary>,
    pub(super) recent_failed_workflows: usize,
}

#[derive(Deserialize)]
pub(in crate::api::system) struct OverviewQuery {
    #[serde(default)]
    pub(super) summary: bool,
}

fn default_true() -> bool {
    true
}

#[derive(Deserialize)]
pub(in crate::api::system) struct DashboardMediaQuery {
    #[serde(default = "default_true")]
    pub(super) include_emby: bool,
    #[serde(default)]
    pub(super) force: bool,
    #[serde(default)]
    pub(super) limit: Option<usize>,
}

#[derive(Deserialize)]
pub(in crate::api::system) struct EmbyPosterQuery {
    #[serde(default)]
    pub(super) tag: Option<String>,
}

pub(super) fn clamp_activity_limit(limit: Option<usize>) -> usize {
    limit.unwrap_or(20).clamp(1, 200)
}
