#[test]
fn test_effective_download_streams_caps_large_batches_and_bounds_by_jobs() {
    use super::super::bridge::effective_download_streams;

    // Small-file batch uses base_dl_streams bounded by job_count
    assert_eq!(effective_download_streams(12, false, 20), 12);
    assert_eq!(effective_download_streams(12, false, 3), 3);
    // Large-file batch (>20MB) caps streams at 4
    assert_eq!(effective_download_streams(12, true, 20), 4);
    assert_eq!(effective_download_streams(2, true, 20), 2);
    assert_eq!(effective_download_streams(12, true, 2), 2);
    // Always at least 1 stream
    assert_eq!(effective_download_streams(0, false, 5), 1);
    assert_eq!(effective_download_streams(8, true, 0), 1);
}

#[test]
fn test_filter_accounts_by_source_roles_blocks_non_readable_and_allows_unprobed_or_error() {
    use super::super::cloud_copy::filter_accounts_by_source_roles;
    use crate::models::{AccountDriveRole, GoogleAccount, GoogleAuthType};
    use std::collections::HashMap;

    let make_acc = |id: &str| GoogleAccount {
        id: id.into(),
        name: id.into(),
        email: format!("{}@local", id),
        auth_type: GoogleAuthType::ServiceAccount,
        client_id: String::new(),
        client_secret: String::new(),
        refresh_token: String::new(),
        sa_private_key: String::new(),
        sa_project_id: String::new(),
        sa_token_uri: String::new(),
        oauth_scopes: String::new(),
        qps_limit: None,
        enabled: true,
        read_only_lock: false,
        created_at: chrono::Utc::now(),
    };
    let accounts = vec![
        make_acc("acc_reader"),
        make_acc("acc_denied"),
        make_acc("acc_error"),
        make_acc("acc_unprobed"),
    ];
    let mut roles = HashMap::new();
    roles.insert(
        "acc_reader".to_string(),
        AccountDriveRole {
            account_id: "acc_reader".into(),
            drive_id: "drv-src".into(),
            role: "viewer".into(),
            can_read: true,
            can_upload: false,
            can_trash_move: false,
            error: String::new(),
            checked_at: chrono::Utc::now(),
        },
    );
    roles.insert(
        "acc_denied".to_string(),
        AccountDriveRole {
            account_id: "acc_denied".into(),
            drive_id: "drv-src".into(),
            role: "no_access".into(),
            can_read: false,
            can_upload: false,
            can_trash_move: false,
            error: String::new(),
            checked_at: chrono::Utc::now(),
        },
    );
    roles.insert(
        "acc_error".to_string(),
        AccountDriveRole {
            account_id: "acc_error".into(),
            drive_id: "drv-src".into(),
            role: "error".into(),
            can_read: false,
            can_upload: false,
            can_trash_move: false,
            error: "transient timeout".into(),
            checked_at: chrono::Utc::now(),
        },
    );

    let filtered = filter_accounts_by_source_roles(&accounts, &roles);
    let ids: Vec<&str> = filtered.iter().map(|a| a.id.as_str()).collect();
    assert_eq!(ids, vec!["acc_reader", "acc_error", "acc_unprobed"]);
}

#[test]
fn test_partition_ready_folder_level_separates_ready_from_deferred() {
    use super::super::cloud_copy::partition_ready_folder_level;
    use crate::models::CloudNode;
    use std::collections::HashMap;

    let make_dir = |id: &str, parent_id: &str| CloudNode {
        id: id.into(),
        drive_id: "drv-1".into(),
        parent_id: parent_id.into(),
        name: id.into(),
        mime_type: "application/vnd.google-apps.folder".into(),
        is_dir: true,
        size: 0,
        md5_checksum: String::new(),
        modified_time: 0,
        trashed: false,
        shortcut_target_id: String::new(),
        shortcut_target_mime: String::new(),
    };
    let mut id_map = HashMap::new();
    id_map.insert("src_root".to_string(), "dst_root".to_string());

    let dirs = vec![
        make_dir("level1_a", "src_root"),
        make_dir("level2_a", "level1_a"),
        make_dir("level1_b", "src_root"),
    ];
    let (ready, next_round) = partition_ready_folder_level(dirs, &id_map);
    assert_eq!(ready.len(), 2);
    assert_eq!(ready[0].0.id, "level1_a");
    assert_eq!(ready[0].1, "dst_root");
    assert_eq!(ready[1].0.id, "level1_b");
    assert_eq!(ready[1].1, "dst_root");
    assert_eq!(next_round.len(), 1);
    assert_eq!(next_round[0].id, "level2_a");
}
