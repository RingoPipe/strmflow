mod approval_locks;
mod approval_safety;
mod approval_validation;
mod commit_and_refresh;
mod conflicts_and_offload;
mod ledger_and_drift;
mod locks_and_cancel;
mod metrics_and_staged;
mod openlist;
mod oversized_meta;
mod unlocked_transfers;

use crate::db::Database;
use crate::models::*;

pub(super) fn parse_prometheus_counter(snapshot: &str, metric_prefix: &str) -> u64 {
    snapshot
        .lines()
        .find_map(|line| {
            line.strip_prefix(metric_prefix)
                .and_then(|rest| rest.trim().parse::<u64>().ok())
        })
        .unwrap_or(0)
}

pub(super) fn make_test_drive_record(drive_id: &str, drive_name: &str, token: &str) -> DriveRecord {
    DriveRecord {
        drive_id: drive_id.to_string(),
        account_id: "acc_appr_helper".to_string(),
        watch_account_id: String::new(),
        pool_id: String::new(),
        pull_concurrency_mode: "auto".into(),
        pull_concurrency: 0,
        pull_stream_cap: 0,
        pull_calibrated_at: None,
        drive_name: drive_name.to_string(),
        remark: String::new(),
        is_team_drive: true,
        start_page_token: token.to_string(),
        watch_channel_id: String::new(),
        watch_resource_id: String::new(),
        watch_expiration: None,
        total_nodes: 0,
        last_full_sync_at: None,
        last_inc_sync_at: None,
        provider_type: Default::default(),
        provider_config_json: "{}".to_string(),
    }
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
        &[CloudNode {
            id: folder_id.to_string(),
            drive_id: drive_id.to_string(),
            parent_id: drive_id.to_string(),
            name: folder_name.to_string(),
            mime_type: "application/vnd.google-apps.folder".to_string(),
            is_dir: true,
            size: 0,
            md5_checksum: String::new(),
            modified_time: 1_700_000_000,
            shortcut_target_id: String::new(),
            shortcut_target_mime: String::new(),
            trashed: false,
        }],
    )
    .await
    .unwrap();
    db.refresh_drive_stats_and_token(drive_id, "tok_appr")
        .await
        .unwrap();
}
