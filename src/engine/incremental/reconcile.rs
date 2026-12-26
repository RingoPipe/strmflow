use super::downstream;
use super::orchestrator::run_drive_incremental_sync_with_outcome;
use super::snapshot::IncrementalSyncStatus;
use super::SyncCoordinator;
use anyhow::Result;

/// Result of post-mutation reconciliation for a drive after File Manager cloud writes.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ReconcileOutcome {
    /// Cloud mutations were committed to SQLite (via Changes API catchup or bulk tree rebuild).
    Committed,
    /// Drive is tokenized and incremental sync deferred advancing `start_page_token` (e.g.
    /// retryable apply errors). `gd_nodes` remains aligned at `base_token` and Rclone refresh
    /// was already dispatched on attempt 1; callers must not mutate `gd_nodes` or re-send Rclone hints.
    Deferred,
    /// Drive is tokenized and incremental sync did not commit (e.g. `changes.list` eventual
    /// consistency lag, mount health abort, or CAS retry exhaustion). Single-writer sync
    /// ownership is preserved: callers must not mutate `gd_nodes` so the next incremental sync
    /// atomically reconciles `gd_nodes`, `.strm`, metadata, and Emby.
    FallbackRequired,
    /// Drive has no `start_page_token` (or does not exist), so the caller must run its locked
    /// SQLite `gd_nodes` fallback and Rclone refresh hints directly.
    Untokenized,
}

impl ReconcileOutcome {
    /// Returns `true` only when the drive is untokenized and the caller should execute its
    /// locked SQLite `gd_nodes` fallback directly.
    pub fn should_write_sqlite_fallback(self) -> bool {
        matches!(self, Self::Untokenized)
    }
}

pub(super) async fn reconcile_drive_after_cloud_mutation(
    coord: &SyncCoordinator,
    drive_id: &str,
    trigger_source: &str,
    mutated_count: usize,
) -> Result<ReconcileOutcome> {
    const BULK_CLOUD_MUTATION_TREE_REFRESH_THRESHOLD: usize = 500;

    let drive_id = drive_id.trim();
    if drive_id.is_empty() {
        return Ok(ReconcileOutcome::Untokenized);
    }
    let Some(drive) = coord.db.get_drive(drive_id).await? else {
        return Ok(ReconcileOutcome::Untokenized);
    };
    if drive.start_page_token.trim().is_empty() {
        return Ok(ReconcileOutcome::Untokenized);
    }
    if mutated_count == 0 {
        return Ok(ReconcileOutcome::Committed);
    }

    if mutated_count >= BULK_CLOUD_MUTATION_TREE_REFRESH_THRESHOLD && drive.is_team_drive {
        return downstream::reconcile_bulk_shared_drive_mutation(
            coord,
            &drive,
            trigger_source,
            mutated_count,
        )
        .await;
    }

    let outcome =
        run_drive_incremental_sync_with_outcome(coord, drive_id, trigger_source, false, None, None)
            .await?;
    match outcome.status {
        IncrementalSyncStatus::Committed => Ok(ReconcileOutcome::Committed),
        IncrementalSyncStatus::Deferred => Ok(ReconcileOutcome::Deferred),
        IncrementalSyncStatus::EmptyChanges
        | IncrementalSyncStatus::MountHealthAborted
        | IncrementalSyncStatus::CasExhausted => Ok(ReconcileOutcome::FallbackRequired),
    }
}

#[cfg(test)]
mod tests {
    use super::ReconcileOutcome;
    use crate::db::Database;
    use crate::engine::SyncCoordinator;
    use crate::gdrive::GoogleDriveHub;
    use crate::integrations::IntegrationDispatcher;
    use crate::models::DriveRecord;
    use tempfile::TempDir;

    fn make_coord() -> (TempDir, SyncCoordinator) {
        let dir = TempDir::new().expect("temp dir");
        let db = Database::open(&dir.path().join("reconcile.db")).expect("open db");
        let (tx, rx) = tokio::sync::watch::channel(false);
        let coord = SyncCoordinator::new(
            db,
            GoogleDriveHub::new("", 4.0).expect("hub"),
            IntegrationDispatcher::new().expect("dispatcher"),
        )
        .with_shutdown_rx(rx)
        .with_shutdown_tx(tx)
        .with_disk_logging_disabled();
        (dir, coord)
    }

    #[test]
    fn reconcile_outcome_only_writes_sqlite_fallback_when_untokenized() {
        assert!(ReconcileOutcome::Untokenized.should_write_sqlite_fallback());
        assert!(!ReconcileOutcome::Committed.should_write_sqlite_fallback());
        assert!(!ReconcileOutcome::Deferred.should_write_sqlite_fallback());
        assert!(!ReconcileOutcome::FallbackRequired.should_write_sqlite_fallback());
    }

    #[tokio::test]
    async fn reconcile_drive_handles_blank_missing_untokenized_zero_mutations_and_shutdown() {
        let (_dir, coord) = make_coord();

        // Blank or missing drive returns Untokenized.
        assert_eq!(
            coord
                .reconcile_drive_after_cloud_mutation("   ", "FileManager", 3)
                .await
                .unwrap(),
            ReconcileOutcome::Untokenized
        );
        assert_eq!(
            coord
                .reconcile_drive_after_cloud_mutation("missing-drv", "FileManager", 3)
                .await
                .unwrap(),
            ReconcileOutcome::Untokenized
        );

        let mut drive = DriveRecord {
            drive_id: "drv-1".to_string(),
            account_id: "acc-1".to_string(),
            watch_account_id: String::new(),
            pool_id: String::new(),
            drive_name: "Movies".to_string(),
            remark: String::new(),
            is_team_drive: true,
            start_page_token: "  ".to_string(),
            total_nodes: 0,
            last_full_sync_at: None,
            last_inc_sync_at: None,
            watch_channel_id: String::new(),
            watch_resource_id: String::new(),
            watch_expiration: None,
            pull_concurrency_mode: "auto".to_string(),
            pull_concurrency: 0,
            pull_stream_cap: 0,
            pull_calibrated_at: None,
            provider_type: Default::default(),
            provider_config_json: "{}".to_string(),
        };
        coord.db.upsert_drive(&drive).await.unwrap();

        // Whitespace-only token is treated as Untokenized.
        assert_eq!(
            coord
                .reconcile_drive_after_cloud_mutation("drv-1", "FileManager", 2)
                .await
                .unwrap(),
            ReconcileOutcome::Untokenized
        );

        // Tokenized drive with mutated_count == 0 short-circuits to Committed.
        drive.start_page_token = "tok-10".to_string();
        coord.db.upsert_drive(&drive).await.unwrap();
        assert_eq!(
            coord
                .reconcile_drive_after_cloud_mutation("drv-1", "FileManager", 0)
                .await
                .unwrap(),
            ReconcileOutcome::Committed
        );

        // Background incremental sync aborts promptly when coordinator is shutting down.
        coord.request_graceful_shutdown();
        let err = coord
            .run_drive_incremental_sync("drv-1", "RealtimeWebhook", false)
            .await
            .expect_err("background incremental sync must abort when shutting down");
        assert!(err.to_string().contains("任务已取消"));
    }
}
