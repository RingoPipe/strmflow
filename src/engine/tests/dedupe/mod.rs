mod bulk_reconcile;
mod cancellation;
mod catchup;
mod path_resolution;
mod policies;
mod scaling_and_heartbeat;
mod scoped;

use super::*;
use crate::db::Database;
use crate::gdrive::GoogleDriveHub;
use crate::integrations::IntegrationDispatcher;
use crate::models::*;
use chrono::Utc;
use std::sync::Arc;

pub(super) fn open_test_coordinator(
    db_name: &str,
) -> (tempfile::TempDir, Database, SyncCoordinator) {
    let tmp_dir = tempfile::TempDir::new().unwrap();
    let db = Database::open(&tmp_dir.path().join(db_name)).unwrap();
    let gdrive = GoogleDriveHub::new("", 4.0).unwrap();
    let dispatcher = IntegrationDispatcher::new().unwrap();
    let coord = SyncCoordinator::new(db.clone(), gdrive, dispatcher);
    (tmp_dir, db, coord)
}

pub(super) fn make_oauth_account(
    id: &str,
    name: &str,
    email: &str,
    read_only_lock: bool,
) -> GoogleAccount {
    GoogleAccount {
        id: id.into(),
        name: name.into(),
        email: email.into(),
        auth_type: GoogleAuthType::OAuth,
        client_id: "cid".into(),
        client_secret: "csec".into(),
        refresh_token: "rt".into(),
        sa_private_key: String::new(),
        sa_project_id: String::new(),
        sa_token_uri: String::new(),
        oauth_scopes: String::new(),
        qps_limit: None,
        enabled: true,
        read_only_lock,
        created_at: Utc::now(),
    }
}

pub(super) fn make_drive_record(
    drive_id: &str,
    account_id: &str,
    drive_name: &str,
    start_page_token: &str,
) -> DriveRecord {
    DriveRecord {
        drive_id: drive_id.into(),
        account_id: account_id.into(),
        watch_account_id: String::new(),
        pool_id: String::new(),
        pull_concurrency_mode: "auto".into(),
        pull_concurrency: 0,
        pull_stream_cap: 0,
        pull_calibrated_at: None,
        drive_name: drive_name.into(),
        remark: String::new(),
        is_team_drive: true,
        start_page_token: start_page_token.into(),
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

pub(super) fn make_dir_node(
    drive_id: &str,
    id: &str,
    parent_id: &str,
    name: &str,
    modified_time: i64,
) -> CloudNode {
    CloudNode {
        id: id.into(),
        drive_id: drive_id.into(),
        parent_id: parent_id.into(),
        name: name.into(),
        mime_type: "application/vnd.google-apps.folder".into(),
        is_dir: true,
        size: 0,
        md5_checksum: String::new(),
        modified_time,
        shortcut_target_id: String::new(),
        shortcut_target_mime: String::new(),
        trashed: false,
    }
}

pub(super) fn make_file_node(
    drive_id: &str,
    id: &str,
    parent_id: &str,
    name: &str,
    size: i64,
    md5: &str,
    modified_time: i64,
) -> CloudNode {
    CloudNode {
        id: id.into(),
        drive_id: drive_id.into(),
        parent_id: parent_id.into(),
        name: name.into(),
        mime_type: "video/x-matroska".into(),
        is_dir: false,
        size,
        md5_checksum: md5.into(),
        modified_time,
        shortcut_target_id: String::new(),
        shortcut_target_mime: String::new(),
        trashed: false,
    }
}

pub(super) fn make_dry_run_pool_config(
    read_accts: Vec<GoogleAccount>,
    strategy: PoolScheduleStrategy,
    cooldown: u64,
) -> crate::engine::dedupe::DedupePoolConfig {
    crate::engine::dedupe::DedupePoolConfig {
        read_accts: Arc::new(read_accts),
        read_pkey: String::new(),
        read_strat: strategy,
        read_cd: cooldown,
        write_accts: Arc::new(Vec::new()),
        write_pkey: String::new(),
        write_strat: strategy,
        write_cd: cooldown,
        eff_conc: 1,
    }
}
