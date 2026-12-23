use crate::engine::incremental::{PendingBroadcast, PendingTaskDownstream};
use crate::engine::SyncCoordinator;
use crate::models::{AppConfig, DownstreamChangeEvent, SyncExecutionStats, SyncTask};
use crate::path_utils::norm_slash_path;
use std::path::PathBuf;

pub(super) async fn build_full_sync_downstream(
    coord: &SyncCoordinator,
    task: &SyncTask,
    cfg: AppConfig,
    stats: &SyncExecutionStats,
    scanned_roots: Vec<(PathBuf, String)>,
    downstream_events: Vec<DownstreamChangeEvent>,
    extra_broadcasts: Vec<PendingBroadcast>,
) -> Option<PendingTaskDownstream> {
    if downstream_events.is_empty() && extra_broadcasts.is_empty() {
        return None;
    }
    let protected_roots: Vec<String> = scanned_roots
        .iter()
        .flat_map(|(r, cp)| [norm_slash_path(&r.to_string_lossy()), norm_slash_path(cp)])
        .collect();
    if !downstream_events.is_empty() {
        coord
            .record_downstream_media_activities(task, &downstream_events, stats.meta_deleted_or_gc)
            .await;
    }
    Some(PendingTaskDownstream {
        cfg,
        task_name: task.name.clone(),
        drive_id: task.drive_id.clone(),
        protected_roots,
        downstream_events,
        broadcast_event: "sync_task".into(),
        broadcast_title: "StrmFlow 同步任务完成".into(),
        stats: stats.clone(),
        extra_broadcasts,
    })
}
