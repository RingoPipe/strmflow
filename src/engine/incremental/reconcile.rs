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

    #[test]
    fn reconcile_outcome_only_writes_sqlite_fallback_when_untokenized() {
        assert!(ReconcileOutcome::Untokenized.should_write_sqlite_fallback());
        assert!(!ReconcileOutcome::Committed.should_write_sqlite_fallback());
        assert!(!ReconcileOutcome::Deferred.should_write_sqlite_fallback());
        assert!(!ReconcileOutcome::FallbackRequired.should_write_sqlite_fallback());
    }
}
