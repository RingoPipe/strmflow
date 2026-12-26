use super::super::super::*;
use super::super::*;
use crate::db::Database;
use crate::engine::SyncCoordinator;
use crate::models::*;

#[tokio::test]
async fn test_cloud_write_paths_enforce_read_only_lock_and_writable_pool() {
    let tmp = tempfile::tempdir().unwrap();
    let data_dir = tmp.path().join("data");
    let root = tmp.path().join("media");
    std::fs::create_dir_all(&data_dir).unwrap();
    std::fs::create_dir_all(&root).unwrap();
    let local_file = root.join("upload.nfo");
    std::fs::write(&local_file, "<movie/>").unwrap();

    let db = Database::open(&data_dir.join("ro_lock.db")).unwrap();
    let mut cfg = db.load_config().unwrap();
    cfg.file_manager_roots.push(FileManagerRoot {
        id: "r-media".into(),
        name: "Media".into(),
        path: root.to_string_lossy().to_string(),
    });
    db.save_config(&cfg).await.unwrap();

    let ro_acc = GoogleAccount {
        id: "acc-ro".into(),
        name: "ReadOnly".into(),
        email: "ro@local".into(),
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
        read_only_lock: true,
        created_at: chrono::Utc::now(),
    };
    let rw_acc = GoogleAccount {
        id: "acc-rw".into(),
        name: "Writable".into(),
        email: "rw@local".into(),
        read_only_lock: false,
        ..ro_acc.clone()
    };
    db.upsert_account(&ro_acc).await.unwrap();
    db.upsert_account(&rw_acc).await.unwrap();

    let ro_drive = DriveRecord {
        drive_id: "drv-ro".into(),
        account_id: "acc-ro".into(),
        watch_account_id: String::new(),
        pool_id: String::new(),
        pull_concurrency_mode: "auto".into(),
        pull_concurrency: 0,
        pull_stream_cap: 0,
        pull_calibrated_at: None,
        drive_name: "LockedDrive".into(),
        remark: String::new(),
        is_team_drive: true,
        start_page_token: "1".into(),
        watch_channel_id: String::new(),
        watch_resource_id: String::new(),
        watch_expiration: None,
        total_nodes: 1,
        last_full_sync_at: None,
        last_inc_sync_at: None,
        provider_type: Default::default(),
        provider_config_json: "{}".to_string(),
    };
    let rw_drive = DriveRecord {
        drive_id: "drv-rw".into(),
        account_id: "acc-rw".into(),
        drive_name: "WritableDrive".into(),
        ..ro_drive.clone()
    };
    db.upsert_drive(&ro_drive).await.unwrap();
    db.upsert_drive(&rw_drive).await.unwrap();

    let node = CloudNode {
        id: "node-1".into(),
        drive_id: "drv-ro".into(),
        parent_id: "drv-ro".into(),
        name: "movie.nfo".into(),
        mime_type: "text/plain".into(),
        is_dir: false,
        size: 16,
        md5_checksum: String::new(),
        modified_time: 1000,
        shortcut_target_id: String::new(),
        shortcut_target_mime: String::new(),
        trashed: false,
    };
    let ro_folder = CloudNode {
        id: "folder-ro".into(),
        drive_id: "drv-ro".into(),
        parent_id: "drv-ro".into(),
        name: "ProtectedDir".into(),
        mime_type: "application/vnd.google-apps.folder".into(),
        is_dir: true,
        size: 0,
        ..node.clone()
    };
    db.replace_drive_tree(&ro_drive, &[node, ro_folder])
        .await
        .unwrap();
    let rw_node = CloudNode {
        id: "node-rw".into(),
        drive_id: "drv-rw".into(),
        parent_id: "drv-rw".into(),
        name: "rw.nfo".into(),
        mime_type: "text/plain".into(),
        is_dir: false,
        size: 8,
        md5_checksum: String::new(),
        modified_time: 1000,
        shortcut_target_id: String::new(),
        shortcut_target_mime: String::new(),
        trashed: false,
    };
    db.replace_drive_tree(&rw_drive, &[rw_node]).await.unwrap();

    let gdrive = crate::gdrive::GoogleDriveHub::new("", 4.0).unwrap();
    let dispatcher = crate::integrations::IntegrationDispatcher::new().unwrap();
    let coord = SyncCoordinator::new(db.clone(), gdrive, dispatcher);

    // 1) Cloud mkdir
    let err = mkdir(
        &coord,
        &FmMkdirReq {
            medium: "gdrive".into(),
            drive_id: "drv-ro".into(),
            parent_id: "drv-ro".into(),
            parent_path: String::new(),
            name: "NewDir".into(),
        },
    )
    .await
    .unwrap_err();
    assert!(is_access_denied_error(&err.to_string()), "mkdir: {}", err);

    // 2) Cloud rename_item
    let err = rename_item(
        &coord,
        &FmRenameReq {
            medium: "gdrive".into(),
            drive_id: "drv-ro".into(),
            item_id: "node-1".into(),
            new_name: "renamed.nfo".into(),
        },
    )
    .await
    .unwrap_err();
    assert!(is_access_denied_error(&err.to_string()), "rename: {}", err);

    // 3) Cloud execute_batch_rename
    let err = execute_batch_rename(
        &coord,
        &FmBatchRenameExecuteReq {
            medium: "gdrive".into(),
            drive_id: "drv-ro".into(),
            items: vec![FmBatchRenamePreviewRow {
                id: "node-1".into(),
                old_name: "movie.nfo".into(),
                new_name: "movie2.nfo".into(),
                changed: true,
                conflict: None,
            }],
        },
    )
    .await
    .unwrap_err();
    assert!(
        is_access_denied_error(&err.to_string()),
        "batch_rename: {}",
        err
    );

    // 4) Cloud delete_items
    let err = delete_items(
        &coord,
        &FmDeleteReq {
            medium: "gdrive".into(),
            drive_id: "drv-ro".into(),
            item_ids: vec!["node-1".into()],
        },
    )
    .await
    .unwrap_err();
    assert!(is_access_denied_error(&err.to_string()), "delete: {}", err);

    // 5) GDrive -> GDrive copy & move (to locked drive)
    let g2g_req = FmTransferReq {
        src_medium: "gdrive".into(),
        src_drive_id: "drv-ro".into(),
        item_ids: vec!["node-1".into()],
        dst_medium: "gdrive".into(),
        dst_drive_id: "drv-ro".into(),
        dst_folder_id: "drv-ro".into(),
        dst_path: String::new(),
        delete_source: false,
    };
    let err = transfer_items(&coord, &g2g_req, false).await.unwrap_err();
    assert!(
        is_access_denied_error(&err.to_string()),
        "g2g copy: {}",
        err
    );
    let err = transfer_items(&coord, &g2g_req, true).await.unwrap_err();
    assert!(
        is_access_denied_error(&err.to_string()),
        "g2g move: {}",
        err
    );

    // 6) Cross-drive move from locked source drive to writable destination drive
    let cross_move_req = FmTransferReq {
        dst_drive_id: "drv-rw".into(),
        dst_folder_id: "drv-rw".into(),
        ..g2g_req.clone()
    };
    let err = transfer_items(&coord, &cross_move_req, true)
        .await
        .unwrap_err();
    assert!(
        is_access_denied_error(&err.to_string()),
        "cross-drive move from locked source: {}",
        err
    );

    // 6b) Cross-drive move/delete_source with empty src_drive_id must be rejected
    let empty_src_req = FmTransferReq {
        src_drive_id: String::new(),
        dst_drive_id: "drv-rw".into(),
        dst_folder_id: "drv-rw".into(),
        delete_source: true,
        ..g2g_req.clone()
    };
    let err = transfer_items(&coord, &empty_src_req, true)
        .await
        .unwrap_err();
    assert!(
        is_access_denied_error(&err.to_string()),
        "empty src_drive_id move must be rejected: {}",
        err
    );
    let err = transfer_items(&coord, &empty_src_req, false)
        .await
        .unwrap_err();
    assert!(
        is_access_denied_error(&err.to_string()),
        "empty src_drive_id delete_source must be rejected: {}",
        err
    );

    // 6c) Spoofed src_drive_id="drv-rw" targeting node-1 (owned by drv-ro) must be rejected
    let spoofed_src_req = FmTransferReq {
        src_drive_id: "drv-rw".into(),
        dst_drive_id: "drv-rw".into(),
        dst_folder_id: "drv-rw".into(),
        delete_source: true,
        ..g2g_req.clone()
    };
    let err = transfer_items(&coord, &spoofed_src_req, true)
        .await
        .unwrap_err();
    assert!(
        is_access_denied_error(&err.to_string()),
        "spoofed src_drive_id move must be rejected: {}",
        err
    );
    let err = transfer_items(&coord, &spoofed_src_req, false)
        .await
        .unwrap_err();
    assert!(
        is_access_denied_error(&err.to_string()),
        "spoofed src_drive_id delete_source must be rejected: {}",
        err
    );

    // 7) Cloud save_file_content
    let err = save_file_content(
        &coord,
        &FmSaveContentReq {
            medium: "gdrive".into(),
            drive_id: "drv-ro".into(),
            item_id: "node-1".into(),
            content: "edited".into(),
        },
    )
    .await
    .unwrap_err();
    assert!(
        is_access_denied_error(&err.to_string()),
        "save_content: {}",
        err
    );

    // 8) Local -> GDrive upload to locked drive
    let err = transfer_items(
        &coord,
        &FmTransferReq {
            src_medium: "local".into(),
            src_drive_id: String::new(),
            item_ids: vec![local_file.to_string_lossy().to_string()],
            dst_medium: "gdrive".into(),
            dst_drive_id: "drv-ro".into(),
            dst_folder_id: "drv-ro".into(),
            dst_path: String::new(),
            delete_source: false,
        },
        false,
    )
    .await
    .unwrap_err();
    assert!(
        is_access_denied_error(&err.to_string()),
        "local->gdrive: {}",
        err
    );

    // 8b) Spoofed writable drive_id="drv-rw" targeting node-1 (owned by drv-ro) must be rejected
    // across delete_items, rename_item, execute_batch_rename, and save_file_content.
    let err = delete_items(
        &coord,
        &FmDeleteReq {
            medium: "gdrive".into(),
            drive_id: "drv-rw".into(),
            item_ids: vec!["node-1".into()],
        },
    )
    .await
    .unwrap_err();
    assert!(
        is_access_denied_error(&err.to_string()),
        "spoofed delete_items must be rejected: {}",
        err
    );

    let err = rename_item(
        &coord,
        &FmRenameReq {
            medium: "gdrive".into(),
            drive_id: "drv-rw".into(),
            item_id: "node-1".into(),
            new_name: "spoofed.nfo".into(),
        },
    )
    .await
    .unwrap_err();
    assert!(
        is_access_denied_error(&err.to_string()),
        "spoofed rename_item must be rejected: {}",
        err
    );

    let err = execute_batch_rename(
        &coord,
        &FmBatchRenameExecuteReq {
            medium: "gdrive".into(),
            drive_id: "drv-rw".into(),
            items: vec![FmBatchRenamePreviewRow {
                id: "node-1".into(),
                old_name: "movie.nfo".into(),
                new_name: "spoofed_batch.nfo".into(),
                changed: true,
                conflict: None,
            }],
        },
    )
    .await
    .unwrap_err();
    assert!(
        is_access_denied_error(&err.to_string()),
        "spoofed execute_batch_rename must be rejected: {}",
        err
    );

    let err = save_file_content(
        &coord,
        &FmSaveContentReq {
            medium: "gdrive".into(),
            drive_id: "drv-rw".into(),
            item_id: "node-1".into(),
            content: "spoofed edit".into(),
        },
    )
    .await
    .unwrap_err();
    assert!(
        is_access_denied_error(&err.to_string()),
        "spoofed save_file_content must be rejected: {}",
        err
    );

    // Malformed URL-injection IDs, trailing-space IDs, cache-miss IDs, and drive-root IDs
    // must all fail closed with ACCESS_DENIED_PREFIX across cloud write endpoints.
    for bad_id in [
        "node-1#bypass",
        "node-1?x=1",
        "node-1 ",
        "../node-1",
        "unindexed-node",
        "drv-rw",
        "root",
        "ROOT",
    ] {
        let err = delete_items(
            &coord,
            &FmDeleteReq {
                medium: "gdrive".into(),
                drive_id: "drv-rw".into(),
                item_ids: vec![bad_id.into()],
            },
        )
        .await
        .unwrap_err();
        assert!(
            is_access_denied_error(&err.to_string()),
            "delete_items must reject '{}': {}",
            bad_id,
            err
        );

        let err = rename_item(
            &coord,
            &FmRenameReq {
                medium: "gdrive".into(),
                drive_id: "drv-rw".into(),
                item_id: bad_id.into(),
                new_name: "injected.nfo".into(),
            },
        )
        .await
        .unwrap_err();
        assert!(
            is_access_denied_error(&err.to_string()),
            "rename_item must reject '{}': {}",
            bad_id,
            err
        );

        let err = execute_batch_rename(
            &coord,
            &FmBatchRenameExecuteReq {
                medium: "gdrive".into(),
                drive_id: "drv-rw".into(),
                items: vec![FmBatchRenamePreviewRow {
                    id: bad_id.into(),
                    old_name: "movie.nfo".into(),
                    new_name: "injected_batch.nfo".into(),
                    changed: true,
                    conflict: None,
                }],
            },
        )
        .await
        .unwrap_err();
        assert!(
            is_access_denied_error(&err.to_string()),
            "execute_batch_rename must reject '{}': {}",
            bad_id,
            err
        );

        let err = save_file_content(
            &coord,
            &FmSaveContentReq {
                medium: "gdrive".into(),
                drive_id: "drv-rw".into(),
                item_id: bad_id.into(),
                content: "injected".into(),
            },
        )
        .await
        .unwrap_err();
        assert!(
            is_access_denied_error(&err.to_string()),
            "save_file_content must reject '{}': {}",
            bad_id,
            err
        );
    }

    // Cloud destination folder IDs on mkdir, cloud->cloud transfer, and local->cloud upload
    // must belong to the authorized writable destination drive (fail-closed on foreign/missing/injected IDs).
    for bad_dst_folder in [
        "folder-ro",
        "drv-ro",
        "folder-ro#bypass",
        "unindexed-folder",
        "root",
        "node-rw",
    ] {
        let err = mkdir(
            &coord,
            &FmMkdirReq {
                medium: "gdrive".into(),
                drive_id: "drv-rw".into(),
                parent_id: bad_dst_folder.into(),
                parent_path: String::new(),
                name: "InjectedDir".into(),
            },
        )
        .await
        .unwrap_err();
        assert!(
            is_access_denied_error(&err.to_string()),
            "mkdir must reject foreign/invalid parent_id '{}': {}",
            bad_dst_folder,
            err
        );

        let err = transfer_items(
            &coord,
            &FmTransferReq {
                src_medium: "gdrive".into(),
                src_drive_id: "drv-rw".into(),
                item_ids: vec!["node-rw".into()],
                dst_medium: "gdrive".into(),
                dst_drive_id: "drv-rw".into(),
                dst_folder_id: bad_dst_folder.into(),
                dst_path: String::new(),
                delete_source: false,
            },
            false,
        )
        .await
        .unwrap_err();
        assert!(
            is_access_denied_error(&err.to_string()),
            "cloud->cloud transfer must reject foreign/invalid dst_folder_id '{}': {}",
            bad_dst_folder,
            err
        );

        let err = transfer_items(
            &coord,
            &FmTransferReq {
                src_medium: "local".into(),
                src_drive_id: String::new(),
                item_ids: vec![local_file.to_string_lossy().to_string()],
                dst_medium: "gdrive".into(),
                dst_drive_id: "drv-rw".into(),
                dst_folder_id: bad_dst_folder.into(),
                dst_path: String::new(),
                delete_source: false,
            },
            false,
        )
        .await
        .unwrap_err();
        assert!(
            is_access_denied_error(&err.to_string()),
            "local->cloud upload must reject foreign/invalid dst_folder_id '{}': {}",
            bad_dst_folder,
            err
        );
    }

    // Defense-in-depth: cloud read/preview/raw-stream/list/download paths must also reject foreign drive nodes.
    let err = preview_file(
        &coord,
        &FmPreviewQuery {
            medium: "gdrive".into(),
            drive_id: "drv-rw".into(),
            item_id: "node-1".into(),
        },
    )
    .await
    .unwrap_err();
    assert!(
        is_access_denied_error(&err.to_string()),
        "preview_file must reject cross-drive node: {}",
        err
    );

    let err = open_raw_stream(
        &coord,
        &FmPreviewQuery {
            medium: "gdrive".into(),
            drive_id: "drv-rw".into(),
            item_id: "node-1".into(),
        },
    )
    .await
    .unwrap_err();
    assert!(
        is_access_denied_error(&err.to_string()),
        "open_raw_stream must reject cross-drive node: {}",
        err
    );

    let err = list_directory(
        &coord,
        &FmListQuery {
            medium: "gdrive".into(),
            drive_id: "drv-rw".into(),
            folder_id: "folder-ro".into(),
            path: String::new(),
            live: false,
        },
    )
    .await
    .unwrap_err();
    assert!(
        is_access_denied_error(&err.to_string()),
        "list_directory must reject cross-drive folder_id: {}",
        err
    );

    let err = transfer_items(
        &coord,
        &FmTransferReq {
            src_medium: "gdrive".into(),
            src_drive_id: "drv-rw".into(),
            item_ids: vec!["node-1".into()],
            dst_medium: "local".into(),
            dst_drive_id: String::new(),
            dst_folder_id: String::new(),
            dst_path: root.to_string_lossy().to_string(),
            delete_source: false,
        },
        false,
    )
    .await
    .unwrap_err();
    assert!(
        is_access_denied_error(&err.to_string()),
        "cloud->local download must reject cross-drive node: {}",
        err
    );

    // 9) Binding a pool with a writable account allows resolve_drive_writable_pool_or_err to succeed
    db.upsert_pool(&AccountPool {
        id: "pool-rw".into(),
        name: "WritablePool".into(),
        description: String::new(),
        strategy: PoolScheduleStrategy::LeastInflight,
        max_concurrency: 4,
        cooldown_base_secs: 15,
        account_ids: vec!["acc-ro".into(), "acc-rw".into()],
        created_at: chrono::Utc::now(),
    })
    .await
    .unwrap();
    let mut pooled_drive = ro_drive.clone();
    pooled_drive.pool_id = "pool-rw".into();
    let pool = resolve_drive_writable_pool_or_err(&coord, &pooled_drive, &ro_acc, true, "test")
        .await
        .unwrap();
    assert_eq!(pool.accts.len(), 1);
    assert_eq!(pool.accts[0].id, "acc-rw");
}
