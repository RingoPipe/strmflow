use super::*;

#[test]
fn drive_record_effective_watch_account_prefers_trimmed_dedicated_id() {
    let mut rec: DriveRecord = serde_json::from_str(
        r#"{
            "drive_id": "drv-1",
            "account_id": "acc-primary",
            "watch_account_id": "  acc-watch  ",
            "drive_name": "Media",
            "is_team_drive": true,
            "start_page_token": "1",
            "watch_channel_id": "",
            "watch_resource_id": "",
            "watch_expiration": null,
            "total_nodes": 0,
            "last_full_sync_at": null,
            "last_inc_sync_at": null
        }"#,
    )
    .expect("DriveRecord should deserialize");
    assert_eq!(rec.effective_watch_account_id(), "acc-watch");

    rec.watch_account_id = "   ".to_string();
    assert_eq!(rec.effective_watch_account_id(), "acc-primary");
}

#[test]
fn sync_task_effective_mappings_uses_explicit_or_fallback() {
    let mut task = SyncTask {
        cloud_monitor_path: String::new(),
        cloud_monitor_folder_id: "root-id".to_string(),
        local_mount_root: "/mnt/gd".to_string(),
        ..SyncTask::default()
    };

    let fallback = task.effective_mappings();
    assert_eq!(fallback.len(), 1);
    assert_eq!(fallback[0].cloud_path, "/");
    assert_eq!(fallback[0].cloud_folder_id, "root-id");
    assert_eq!(fallback[0].local_mount_path, "/mnt/gd");

    task.folder_mappings = vec![
        TaskFolderMapping {
            cloud_path: "   ".to_string(),
            cloud_folder_id: String::new(),
            strm_sub_dir: String::new(),
            local_mount_path: String::new(),
        },
        TaskFolderMapping {
            cloud_path: "/Movies".to_string(),
            cloud_folder_id: "fld-movies".to_string(),
            strm_sub_dir: "Movies".to_string(),
            local_mount_path: "/mnt/gd/Movies".to_string(),
        },
    ];
    let explicit = task.effective_mappings();
    assert_eq!(explicit.len(), 1);
    assert_eq!(explicit[0].cloud_path, "/Movies");
    assert_eq!(explicit[0].strm_sub_dir, "Movies");
}

#[test]
fn format_oversized_meta_reason_formats_mb_and_gb() {
    let mb_msg = format_oversized_meta_reason(2, 150 * 1024 * 1024, 100);
    assert!(mb_msg.contains("2"));
    assert!(mb_msg.contains("100 MB"));
    assert!(mb_msg.contains("150.0 MB"));

    let gb_msg = format_oversized_meta_reason(3, 2 * 1024 * 1024 * 1024, 100);
    assert!(gb_msg.contains("3"));
    assert!(gb_msg.contains("2.00 GB"));
}

#[test]
fn is_truly_zero_byte_file_excludes_dirs_google_docs_and_shortcuts() {
    let base = CloudNode {
        id: "n1".to_string(),
        drive_id: "d1".to_string(),
        parent_id: "p1".to_string(),
        name: "empty.mkv".to_string(),
        mime_type: "video/x-matroska".to_string(),
        is_dir: false,
        size: 0,
        md5_checksum: String::new(),
        modified_time: 0,
        shortcut_target_id: String::new(),
        shortcut_target_mime: String::new(),
        trashed: false,
    };
    assert!(is_truly_zero_byte_file(&base));

    let mut dir = base.clone();
    dir.is_dir = true;
    assert!(!is_truly_zero_byte_file(&dir));

    let mut doc = base.clone();
    doc.mime_type = "application/vnd.google-apps.document".to_string();
    assert!(!is_truly_zero_byte_file(&doc));

    let mut shortcut = base.clone();
    shortcut.shortcut_target_id = "target-1".to_string();
    assert!(!is_truly_zero_byte_file(&shortcut));

    let mut non_empty = base;
    non_empty.size = 1024;
    assert!(!is_truly_zero_byte_file(&non_empty));
}

#[test]
fn approval_batch_and_breaker_meta_skip_none_fields() {
    let batch = PendingApprovalBatch {
        id: "appr-1".to_string(),
        kind: ApprovalBatchKind::OversizedMeta,
        task_id: "t1".to_string(),
        ..PendingApprovalBatch::default()
    };
    let json = serde_json::to_string(&batch).expect("PendingApprovalBatch should serialize");
    assert!(json.contains("\"kind\":\"oversized_meta\""));
    assert!(!json.contains("breaker_meta"));

    let meta = CircuitBreakerMeta {
        rule: "count".to_string(),
        source: None,
        ..CircuitBreakerMeta::default()
    };
    let meta_json = serde_json::to_string(&meta).expect("CircuitBreakerMeta should serialize");
    assert!(!meta_json.contains("source"));
}
