use super::super::super::types::FmSyncSelectedReq;
use crate::engine::SyncCoordinator;
use crate::integrations::RcloneRefreshHint;
use crate::models::{AppConfig, DownstreamChangeEvent};
use std::path::Path;

pub(in super::super) async fn emit_sync_notifications(
    coord: &SyncCoordinator,
    cfg: &AppConfig,
    req: &FmSyncSelectedReq,
    rclone_hints: &[RcloneRefreshHint],
    events: &[DownstreamChangeEvent],
    out_root: &Path,
) {
    if !req.dry_run && req.notify_rclone && !rclone_hints.is_empty() {
        let rc_report = coord
            .dispatcher
            .notify_rclone_report(
                &cfg.rclone_shared_mappings,
                &cfg.rclone_targets,
                rclone_hints,
                false,
            )
            .await;
        for (is_failure, msg) in rc_report.into_classified_logs() {
            let level = if is_failure { "WARN" } else { "INFO" };
            coord.emit_log(level, "Rclone", msg);
        }
    }
    if !req.dry_run && req.notify_emby && !events.is_empty() {
        let emby_logs = coord
            .dispatcher
            .notify_emby_changes(
                &cfg.emby_servers,
                events,
                &[out_root.to_string_lossy().to_string()],
            )
            .await;
        for msg in emby_logs {
            coord.emit_log("INFO", "Emby", msg);
        }
    }
}
