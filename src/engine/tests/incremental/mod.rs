mod backlog_and_remove_retry;
mod cancel_backfill_post_commit;
mod cancel_deferred;
mod circuit_breaker;
mod circuit_breaker_ledger;
mod deferral_and_wash;
mod delete_guard;
mod downstream;
mod error_classification;
mod locks_and_watch;
mod meta_backoff_dedup;
mod meta_downloads;
mod meta_uploads;
mod reconcile;
mod task_locking;
mod unlocked_transfers;

use crate::models::*;

pub(super) fn make_hardening_test_fixture(
    tag: &str,
    strm_dir: &std::path::Path,
) -> (GoogleAccount, DriveRecord, SyncTask) {
    let mut acc = super::make_test_oauth_account(
        &format!("acc_{}", tag),
        "Acc",
        &format!("{}@example.com", tag),
        true,
    );
    acc.client_id.clear();
    acc.client_secret.clear();
    acc.refresh_token.clear();

    let mut drive =
        super::build_test_drive_record(&format!("drv_{}", tag), &acc.id, "MediaDrive", "1");
    drive.total_nodes = 25;

    let mut task =
        super::make_test_meta_task(&drive.drive_id, strm_dir, std::path::Path::new("/mnt"));
    task.id = format!("task_{}", tag);
    task.name = format!("Task_{}", tag);
    task.realtime_webhook_enabled = false;
    task.strm_exts = ".mkv,.m2ts".into();
    task.download_missing_meta = false;
    task.meta_exts = ".nfo".into();
    task.conflict_policy = MetaConflictPolicy::KeepLocal;
    task.circuit_breaker_enabled = true;
    task.max_delete_count = 200;
    task.max_delete_ratio = 0.50;
    (acc, drive, task)
}

pub(super) fn make_cb_test_drive(
    drive_id: &str,
    account_id: &str,
    drive_name: &str,
) -> DriveRecord {
    super::build_test_drive_record(drive_id, account_id, drive_name, "1")
}
