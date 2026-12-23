use crate::engine::SyncCoordinator;
use crate::integrations::RcloneRefreshHint;
use crate::models::{AppConfig, DownstreamChangeEvent};

pub(super) async fn notify_migration_downstream(
    coord: &SyncCoordinator,
    cfg: &AppConfig,
    emby_events: &[DownstreamChangeEvent],
    protected_roots: &[String],
    rclone_hints: &[RcloneRefreshHint],
    refresh_emby: bool,
    refresh_rclone: bool,
) -> (bool, Vec<String>) {
    let mut logs = Vec::new();
    let mut emby_notified = false;

    if refresh_rclone && !rclone_hints.is_empty() {
        let rc_logs = coord
            .dispatcher
            .notify_rclone(
                &cfg.rclone_shared_mappings,
                &cfg.rclone_targets,
                rclone_hints,
                false,
            )
            .await;
        for line in rc_logs {
            coord.emit_log("INFO", "MediaMigrate", line.clone());
            logs.push(line);
        }
        let alist_paths: Vec<(String, bool)> = rclone_hints
            .iter()
            .map(|h| (h.path.clone(), h.is_dir))
            .collect();
        let al_logs = coord
            .dispatcher
            .notify_alist(&cfg.alist_targets, &alist_paths)
            .await;
        for line in al_logs {
            coord.emit_log("INFO", "MediaMigrate", line.clone());
            logs.push(line);
        }
    }

    if refresh_emby && !emby_events.is_empty() {
        let emby_logs = coord
            .dispatcher
            .notify_emby_changes(&cfg.emby_servers, emby_events, protected_roots)
            .await;
        if !emby_logs.is_empty() {
            emby_notified = true;
        }
        for line in emby_logs {
            coord.emit_log("INFO", "MediaMigrate", line.clone());
            logs.push(line);
        }
    }

    (emby_notified, logs)
}
