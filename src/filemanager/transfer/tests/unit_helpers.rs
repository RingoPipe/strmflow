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

    // Empty and all-stalled inputs return empty ready vectors cleanly.
    let (empty_ready, empty_next) = partition_ready_folder_level(Vec::new(), &id_map);
    assert!(empty_ready.is_empty());
    assert!(empty_next.is_empty());

    let stalled = vec![make_dir("orphan_a", "missing_parent")];
    let (stalled_ready, stalled_next) = partition_ready_folder_level(stalled, &id_map);
    assert!(stalled_ready.is_empty());
    assert_eq!(stalled_next.len(), 1);
    assert_eq!(stalled_next[0].id, "orphan_a");
}

#[test]
fn test_build_folder_file_jobs_maps_parents_and_errors_on_unmapped_parent() {
    use super::super::cloud_copy::build_folder_file_jobs;
    use crate::models::CloudNode;
    use std::collections::HashMap;

    let make_file = |id: &str, parent_id: &str, name: &str| CloudNode {
        id: id.into(),
        drive_id: "drv-1".into(),
        parent_id: parent_id.into(),
        name: name.into(),
        mime_type: "video/x-matroska".into(),
        is_dir: false,
        size: 1024,
        md5_checksum: String::new(),
        modified_time: 0,
        trashed: false,
        shortcut_target_id: String::new(),
        shortcut_target_mime: String::new(),
    };
    let id_map = HashMap::from([
        ("src_root".to_string(), "dst_root".to_string()),
        ("src_sub".to_string(), "dst_sub".to_string()),
    ]);

    let ok_jobs = build_folder_file_jobs(
        vec![
            make_file("f1", "src_root", "ep1.mkv"),
            make_file("f2", "src_sub", "ep2.mkv"),
        ],
        &id_map,
    )
    .unwrap();
    assert_eq!(ok_jobs.len(), 2);
    assert_eq!(ok_jobs[0].1, "dst_root");
    assert_eq!(ok_jobs[1].1, "dst_sub");

    let err = build_folder_file_jobs(vec![make_file("f3", "unmapped_dir", "ep3.mkv")], &id_map)
        .unwrap_err();
    let msg = err.to_string();
    assert!(msg.contains("ep3.mkv"));
    assert!(msg.contains("unmapped_dir"));
}

#[tokio::test]
async fn test_transfer_items_rejects_unsupported_medium_combination() {
    use crate::db::Database;
    use crate::engine::SyncCoordinator;
    use crate::filemanager::transfer::transfer_items;
    use crate::filemanager::types::FmTransferReq;
    use crate::gdrive::GoogleDriveHub;
    use crate::integrations::IntegrationDispatcher;

    let tmp = tempfile::tempdir().unwrap();
    let db = Database::open(&tmp.path().join("unsupported_medium.db")).unwrap();
    let gdrive = GoogleDriveHub::new("", 4.0).unwrap();
    let coord = SyncCoordinator::new(db, gdrive, IntegrationDispatcher::new().unwrap());

    let req = FmTransferReq {
        src_medium: "s3".into(),
        src_drive_id: String::new(),
        item_ids: vec!["x".into()],
        dst_medium: "local".into(),
        dst_drive_id: String::new(),
        dst_path: "/tmp".into(),
        dst_folder_id: String::new(),
        delete_source: false,
    };
    let err = transfer_items(&coord, &req, false).await.unwrap_err();
    assert!(err.to_string().contains("不支持的跨介质传输组合"));

    // Local move fallback with AlreadyExists must report target conflict without overwriting.
    let allowed = tmp.path().join("media");
    std::fs::create_dir_all(&allowed).unwrap();
    let src_f = allowed.join("src.mkv");
    let dst_f = allowed.join("dst.mkv");
    std::fs::write(&src_f, b"SRC").unwrap();
    std::fs::write(&dst_f, b"DST").unwrap();
    let item = super::super::local::LocalTransferItem {
        raw: src_f.to_string_lossy().to_string(),
        src: src_f.clone(),
        dst: dst_f.clone(),
        fname: std::ffi::OsString::from("dst.mkv"),
    };
    let mut out = crate::filemanager::types::FmOpResult {
        succeeded: 0,
        failed: 0,
        messages: Vec::new(),
        errors: Vec::new(),
    };
    super::super::local::execute_local_move_item_with_rename(
        &coord,
        &item,
        false,
        std::slice::from_ref(&allowed),
        &mut out,
        |_, _| Err(std::io::Error::from(std::io::ErrorKind::AlreadyExists)),
    );
    assert_eq!(out.succeeded, 0);
    assert_eq!(out.failed, 1);
    assert!(out.errors[0].contains("拒绝覆盖"));
    assert_eq!(std::fs::read(&src_f).unwrap(), b"SRC");
    assert_eq!(std::fs::read(&dst_f).unwrap(), b"DST");

    coord.shutdown_log_writer().await;
}
