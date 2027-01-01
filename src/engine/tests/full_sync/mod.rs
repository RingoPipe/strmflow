mod approval_downstream;
mod approval_locks;
mod approval_safety;
mod approval_validation;
mod commit_and_refresh;
mod conflicts_and_offload;
mod edge_cases;
mod ledger_and_drift;
mod locks_and_cancel;
mod metrics_and_staged;
mod openlist;
mod oversized_meta;
mod unlocked_transfers;

use crate::db::Database;
use crate::models::*;

pub(super) fn make_test_drive_record(drive_id: &str, drive_name: &str, token: &str) -> DriveRecord {
    super::build_test_drive_record(drive_id, "acc_appr_helper", drive_name, token)
}

pub(super) async fn seed_indexed_approval_drive(
    db: &Database,
    drive_id: &str,
    drive_name: &str,
    folder_id: &str,
    folder_name: &str,
) {
    let drive = make_test_drive_record(drive_id, drive_name, "tok_appr");
    db.upsert_drive(&drive).await.unwrap();
    db.replace_drive_tree(
        &drive,
        &[super::make_test_dir_node(
            drive_id,
            folder_id,
            drive_id,
            folder_name,
            1_700_000_000,
        )],
    )
    .await
    .unwrap();
    db.refresh_drive_stats_and_token(drive_id, "tok_appr")
        .await
        .unwrap();
}
