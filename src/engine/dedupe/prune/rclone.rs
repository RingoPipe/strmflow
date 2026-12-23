use crate::engine::SyncCoordinator;
use crate::integrations::RcloneRefreshHint;
use crate::models::{DedupeActionItem, DriveDedupeReport};

pub(in crate::engine::dedupe) async fn notify_dedupe_rclone_hints(
    coord: &SyncCoordinator,
    drive_name: &str,
    rclone_hints: &[RcloneRefreshHint],
    report: &mut DriveDedupeReport,
) {
    if rclone_hints.is_empty() {
        return;
    }
    if let Ok(cfg) = coord.db.load_config() {
        let rc_logs = coord
            .dispatcher
            .notify_rclone(
                &cfg.rclone_shared_mappings,
                &cfg.rclone_targets,
                rclone_hints,
                true,
            )
            .await;
        for msg in rc_logs {
            coord.emit_log("INFO", "Rclone", msg.clone());
            if report.actions.len() < 320 {
                report.actions.push(DedupeActionItem {
                    kind: "rclone_refresh".into(),
                    path: drive_name.to_string(),
                    node_id: String::new(),
                    detail: msg,
                });
            }
        }
    }
}
