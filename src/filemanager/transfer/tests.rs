use super::super::*;
use super::*;
use crate::db::Database;
use crate::engine::SyncCoordinator;
use crate::models::*;
use std::sync::Arc;

#[tokio::test]
async fn test_local_transfer_items_rejects_collisions_without_overwriting() {
    let tmp = tempfile::tempdir().unwrap();
    let data_dir = tmp.path().join("data");
    let root = tmp.path().join("media");
    let src_dir = root.join("src");
    let dst_dir = root.join("dst");
    std::fs::create_dir_all(&data_dir).unwrap();
    std::fs::create_dir_all(&src_dir).unwrap();
    std::fs::create_dir_all(&dst_dir).unwrap();

    let src_file = src_dir.join("ep01.mkv");
    let dst_file = dst_dir.join("ep01.mkv");
    std::fs::write(&src_file, "NEW_CONTENT").unwrap();
    std::fs::write(&dst_file, "ORIGINAL_CONTENT").unwrap();

    let db = Database::open(&data_dir.join("collision.db")).unwrap();
    let mut cfg = db.load_config().unwrap();
    cfg.file_manager_roots.push(FileManagerRoot {
        id: "r-media".into(),
        name: "Media".into(),
        path: root.to_string_lossy().to_string(),
    });
    db.save_config(&cfg).await.unwrap();
    let gdrive = crate::gdrive::GoogleDriveHub::new("", 4.0).unwrap();
    let dispatcher = crate::integrations::IntegrationDispatcher::new().unwrap();
    let coord = SyncCoordinator::new(db, gdrive, dispatcher);

    let req = FmTransferReq {
        src_medium: "local".into(),
        src_drive_id: String::new(),
        item_ids: vec![src_file.to_string_lossy().to_string()],
        dst_medium: "local".into(),
        dst_drive_id: String::new(),
        dst_folder_id: String::new(),
        dst_path: dst_dir.to_string_lossy().to_string(),
        delete_source: false,
    };

    // Copy collision must fail and preserve both files
    let copy_res = transfer_items(&coord, &req, false).await.unwrap();
    assert_eq!(copy_res.succeeded, 0);
    assert_eq!(copy_res.failed, 1);
    assert_eq!(
        std::fs::read_to_string(&dst_file).unwrap(),
        "ORIGINAL_CONTENT"
    );
    assert_eq!(std::fs::read_to_string(&src_file).unwrap(), "NEW_CONTENT");

    // Move collision must fail and preserve both files
    let move_res = transfer_items(&coord, &req, true).await.unwrap();
    assert_eq!(move_res.succeeded, 0);
    assert_eq!(move_res.failed, 1);
    assert_eq!(
        std::fs::read_to_string(&dst_file).unwrap(),
        "ORIGINAL_CONTENT"
    );
    assert_eq!(std::fs::read_to_string(&src_file).unwrap(), "NEW_CONTENT");

    // Broken symlink at destination must also be treated as a collision (via symlink_metadata)
    #[cfg(unix)]
    {
        use std::os::unix::fs::symlink;
        let src_link_test = src_dir.join("broken_target.mkv");
        std::fs::write(&src_link_test, "SRC_DATA").unwrap();
        let dst_broken_link = dst_dir.join("broken_target.mkv");
        symlink(root.join("nonexistent_file.mkv"), &dst_broken_link).unwrap();

        let req_link = FmTransferReq {
            item_ids: vec![src_link_test.to_string_lossy().to_string()],
            ..req.clone()
        };
        let res_link = transfer_items(&coord, &req_link, false).await;
        assert!(
            res_link.is_err(),
            "transfer_items must reject broken symlink at destination"
        );
        assert!(std::fs::symlink_metadata(&dst_broken_link)
            .unwrap()
            .file_type()
            .is_symlink());
    }
}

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

#[tokio::test]
async fn test_local_write_guards_block_root_mutation_trailing_slash_symlink_and_cyclic_copy() {
    let tmp = tempfile::tempdir().unwrap();
    let data_dir = tmp.path().join("data");
    let allowed_root = tmp.path().join("allowed");
    let move_dst_root = tmp.path().join("move_dst");
    std::fs::create_dir_all(&data_dir).unwrap();
    std::fs::create_dir_all(&allowed_root).unwrap();
    std::fs::create_dir_all(&move_dst_root).unwrap();

    let keep_file = allowed_root.join("keep.txt");
    std::fs::write(&keep_file, "keep").unwrap();

    let db = Database::open(&data_dir.join("guards.db")).unwrap();
    let mut cfg = db.load_config().unwrap();
    cfg.file_manager_roots.push(FileManagerRoot {
        id: "r1".into(),
        name: "Allowed".into(),
        path: allowed_root.to_string_lossy().to_string(),
    });
    cfg.file_manager_roots.push(FileManagerRoot {
        id: "r2".into(),
        name: "MoveDst".into(),
        path: move_dst_root.to_string_lossy().to_string(),
    });
    db.save_config(&cfg).await.unwrap();

    let gdrive = crate::gdrive::GoogleDriveHub::new("", 4.0).unwrap();
    let dispatcher = crate::integrations::IntegrationDispatcher::new().unwrap();
    let coord = SyncCoordinator::new(db, gdrive, dispatcher);

    // Read-only browse/listing of configured allowed_root must continue to succeed
    let listed = list_directory(
        &coord,
        &FmListQuery {
            medium: "local".into(),
            drive_id: String::new(),
            folder_id: String::new(),
            path: allowed_root.to_string_lossy().to_string(),
            live: false,
        },
    )
    .await
    .unwrap();
    assert_eq!(listed.entries.len(), 1);

    // Mutating configured allowed_root itself must be rejected with ACCESS_DENIED_PREFIX
    let root_str = allowed_root.to_string_lossy().to_string();

    let err = delete_items(
        &coord,
        &FmDeleteReq {
            medium: "local".into(),
            drive_id: String::new(),
            item_ids: vec![root_str.clone()],
        },
    )
    .await
    .unwrap_err();
    assert!(
        is_access_denied_error(&err.to_string()),
        "delete allowed_root must be denied: {}",
        err
    );
    assert!(allowed_root.exists());

    let err = rename_item(
        &coord,
        &FmRenameReq {
            medium: "local".into(),
            drive_id: String::new(),
            item_id: root_str.clone(),
            new_name: "renamed_root".into(),
        },
    )
    .await
    .unwrap_err();
    assert!(
        is_access_denied_error(&err.to_string()),
        "rename allowed_root must be denied: {}",
        err
    );
    assert!(allowed_root.exists());

    let err = execute_batch_rename(
        &coord,
        &FmBatchRenameExecuteReq {
            medium: "local".into(),
            drive_id: String::new(),
            items: vec![FmBatchRenamePreviewRow {
                id: root_str.clone(),
                old_name: "allowed".into(),
                new_name: "renamed_root_batch".into(),
                changed: true,
                conflict: None,
            }],
        },
    )
    .await
    .unwrap_err();
    assert!(
        is_access_denied_error(&err.to_string()),
        "batch rename allowed_root must be denied: {}",
        err
    );
    assert!(allowed_root.exists());

    let err = transfer_items(
        &coord,
        &FmTransferReq {
            src_medium: "local".into(),
            src_drive_id: String::new(),
            item_ids: vec![root_str.clone()],
            dst_medium: "local".into(),
            dst_drive_id: String::new(),
            dst_folder_id: String::new(),
            dst_path: move_dst_root.to_string_lossy().to_string(),
            delete_source: false,
        },
        true,
    )
    .await
    .unwrap_err();
    assert!(
        is_access_denied_error(&err.to_string()),
        "move allowed_root must be denied: {}",
        err
    );
    assert!(allowed_root.exists());

    // Mutating an ancestor directory of a nested configured root must also be rejected
    let nested_ancestor = allowed_root.join("strm");
    let nested_root = nested_ancestor.join("anime");
    let sibling_dir = nested_ancestor.join("movies");
    std::fs::create_dir_all(&nested_root).unwrap();
    std::fs::create_dir_all(&sibling_dir).unwrap();
    let mut cfg_nested = coord.db.load_config().unwrap();
    cfg_nested.file_manager_roots.push(FileManagerRoot {
        id: "r-nested".into(),
        name: "NestedAnime".into(),
        path: nested_root.to_string_lossy().to_string(),
    });
    coord.db.save_config(&cfg_nested).await.unwrap();

    let ancestor_str = nested_ancestor.to_string_lossy().to_string();
    let err = delete_items(
        &coord,
        &FmDeleteReq {
            medium: "local".into(),
            drive_id: String::new(),
            item_ids: vec![ancestor_str.clone()],
        },
    )
    .await
    .unwrap_err();
    assert!(
        is_access_denied_error(&err.to_string()),
        "delete ancestor of nested root must be denied: {}",
        err
    );
    assert!(nested_root.exists());

    let err = rename_item(
        &coord,
        &FmRenameReq {
            medium: "local".into(),
            drive_id: String::new(),
            item_id: ancestor_str.clone(),
            new_name: "strm_renamed".into(),
        },
    )
    .await
    .unwrap_err();
    assert!(
        is_access_denied_error(&err.to_string()),
        "rename ancestor of nested root must be denied: {}",
        err
    );
    assert!(nested_root.exists());

    let err = transfer_items(
        &coord,
        &FmTransferReq {
            src_medium: "local".into(),
            src_drive_id: String::new(),
            item_ids: vec![ancestor_str],
            dst_medium: "local".into(),
            dst_drive_id: String::new(),
            dst_folder_id: String::new(),
            dst_path: move_dst_root.to_string_lossy().to_string(),
            delete_source: false,
        },
        true,
    )
    .await
    .unwrap_err();
    assert!(
        is_access_denied_error(&err.to_string()),
        "move ancestor of nested root must be denied: {}",
        err
    );
    assert!(nested_root.exists());

    // Sibling directory under the ancestor (not containing any configured root) remains mutable
    let del_sib = delete_items(
        &coord,
        &FmDeleteReq {
            medium: "local".into(),
            drive_id: String::new(),
            item_ids: vec![sibling_dir.to_string_lossy().to_string()],
        },
    )
    .await
    .unwrap();
    assert_eq!(del_sib.succeeded, 1);
    assert!(!sibling_dir.exists());

    // Unix-specific trailing-slash symlink deletion & cyclic in-root symlink copy guards
    #[cfg(unix)]
    {
        use std::os::unix::fs::symlink;

        // Trailing-slash directory symlink delete must remove only the symlink and preserve target contents
        let target_dir = allowed_root.join("real_target");
        std::fs::create_dir_all(&target_dir).unwrap();
        let target_file = target_dir.join("precious.mkv");
        std::fs::write(&target_file, "DO_NOT_DELETE").unwrap();
        let link_dir = allowed_root.join("link_dir");
        symlink(&target_dir, &link_dir).unwrap();

        let del_res = delete_items(
            &coord,
            &FmDeleteReq {
                medium: "local".into(),
                drive_id: String::new(),
                item_ids: vec![format!("{}/", link_dir.to_string_lossy())],
            },
        )
        .await
        .unwrap();
        assert_eq!(del_res.succeeded, 1);
        assert_eq!(del_res.failed, 0);
        assert!(
            std::fs::symlink_metadata(&link_dir).is_err(),
            "symlink itself must be removed"
        );
        assert!(target_dir.exists(), "target directory must be preserved");
        assert_eq!(
            std::fs::read_to_string(&target_file).unwrap(),
            "DO_NOT_DELETE",
            "files inside symlink target directory must be preserved"
        );

        // Cyclic in-root symlink copy must abort cleanly without infinite recursion
        let cyclic_src = allowed_root.join("cyclic_src");
        let cyclic_sub = cyclic_src.join("sub");
        std::fs::create_dir_all(&cyclic_sub).unwrap();
        std::fs::write(cyclic_sub.join("a.txt"), "hello").unwrap();
        let loop_link = cyclic_sub.join("loop_to_parent");
        symlink(&cyclic_src, &loop_link).unwrap();

        let copy_dst = allowed_root.join("cyclic_dst");
        std::fs::create_dir_all(&copy_dst).unwrap();
        let copy_res = transfer_items(
            &coord,
            &FmTransferReq {
                src_medium: "local".into(),
                src_drive_id: String::new(),
                item_ids: vec![cyclic_src.to_string_lossy().to_string()],
                dst_medium: "local".into(),
                dst_drive_id: String::new(),
                dst_folder_id: String::new(),
                dst_path: copy_dst.to_string_lossy().to_string(),
                delete_source: false,
            },
            false,
        )
        .await
        .unwrap();
        assert_eq!(copy_res.succeeded, 0);
        assert_eq!(copy_res.failed, 1);
        assert!(
            !copy_res.errors.is_empty(),
            "cyclic symlink copy must record an error"
        );
        assert!(
            !copy_dst
                .join("cyclic_src")
                .join("sub")
                .join("loop_to_parent")
                .exists(),
            "cyclic symlink destination directory must not be created"
        );
    }
}

#[tokio::test]
async fn test_local_filemanager_async_ops_offloaded_end_to_end() {
    let tmp = tempfile::tempdir().unwrap();
    let data_dir = tmp.path().join("data");
    let root_dir = tmp.path().join("media");
    std::fs::create_dir_all(&data_dir).unwrap();
    std::fs::create_dir_all(&root_dir).unwrap();

    let db = crate::db::Database::open(&data_dir.join("strmflow.db")).unwrap();
    let mut cfg = db.load_config().unwrap();
    cfg.file_manager_roots.push(FileManagerRoot {
        id: "r1".into(),
        name: "Media".into(),
        path: root_dir.to_string_lossy().to_string(),
    });
    db.save_config(&cfg).await.unwrap();
    let coord = SyncCoordinator::new(
        db,
        crate::gdrive::GoogleDriveHub::new("", 4.0).unwrap(),
        crate::integrations::IntegrationDispatcher::new().unwrap(),
    );

    // 1. mkdir
    let sub = mkdir(
        &coord,
        &FmMkdirReq {
            medium: "local".into(),
            drive_id: String::new(),
            parent_id: String::new(),
            parent_path: root_dir.to_string_lossy().to_string(),
            name: "sub".into(),
        },
    )
    .await
    .unwrap();
    assert!(sub.is_dir);

    // 2. save_file_content
    let note_path = root_dir.join("note.txt");
    save_file_content(
        &coord,
        &FmSaveContentReq {
            medium: "local".into(),
            drive_id: String::new(),
            item_id: note_path.to_string_lossy().to_string(),
            content: "hello async world".into(),
        },
    )
    .await
    .unwrap();
    assert_eq!(
        std::fs::read_to_string(&note_path).unwrap(),
        "hello async world"
    );

    // 3. list_directory
    let listed = list_directory(
        &coord,
        &FmListQuery {
            medium: "local".into(),
            drive_id: String::new(),
            folder_id: String::new(),
            path: root_dir.to_string_lossy().to_string(),
            live: false,
        },
    )
    .await
    .unwrap();
    assert_eq!(listed.entries.len(), 2);

    // 4. rename_item
    rename_item(
        &coord,
        &FmRenameReq {
            medium: "local".into(),
            drive_id: String::new(),
            item_id: note_path.to_string_lossy().to_string(),
            new_name: "renamed.txt".into(),
        },
    )
    .await
    .unwrap();
    let renamed_path = root_dir.join("renamed.txt");
    assert!(renamed_path.exists());

    // 5. transfer_items (local copy into sub/)
    let copy_res = transfer_items(
        &coord,
        &FmTransferReq {
            src_medium: "local".into(),
            src_drive_id: String::new(),
            item_ids: vec![renamed_path.to_string_lossy().to_string()],
            dst_medium: "local".into(),
            dst_drive_id: String::new(),
            dst_folder_id: String::new(),
            dst_path: root_dir.join("sub").to_string_lossy().to_string(),
            delete_source: false,
        },
        false,
    )
    .await
    .unwrap();
    assert_eq!(copy_res.succeeded, 1);
    assert!(root_dir.join("sub").join("renamed.txt").exists());

    // 6. delete_items
    let del_res = delete_items(
        &coord,
        &FmDeleteReq {
            medium: "local".into(),
            drive_id: String::new(),
            item_ids: vec![
                renamed_path.to_string_lossy().to_string(),
                root_dir.join("sub").to_string_lossy().to_string(),
            ],
        },
    )
    .await
    .unwrap();
    assert_eq!(del_res.succeeded, 2);
    assert!(!renamed_path.exists());
    assert!(!root_dir.join("sub").exists());
}

#[tokio::test]
async fn test_copy_cloud_folder_recursive_pooled_level_parallel_and_bounded() {
    use axum::{
        extract::Path as AxumPath,
        http::{HeaderMap, StatusCode},
        routing::post,
        Json, Router,
    };
    use parking_lot::Mutex;
    use std::collections::HashSet;
    use std::sync::atomic::{AtomicUsize, Ordering};
    use std::time::{Duration, Instant};

    let tmp = tempfile::tempdir().unwrap();
    let db = crate::db::Database::open(&tmp.path().join("fm_pool_copy.db")).unwrap();

    let make_acc = |id: &str, read_only: bool| GoogleAccount {
        id: id.into(),
        name: id.into(),
        email: format!("{}@example.com", id),
        auth_type: GoogleAuthType::OAuth,
        client_id: "cid".into(),
        client_secret: "csec".into(),
        refresh_token: "rt".into(),
        sa_private_key: String::new(),
        sa_project_id: String::new(),
        sa_token_uri: String::new(),
        oauth_scopes: String::new(),
        qps_limit: Some(200.0),
        enabled: true,
        read_only_lock: read_only,
        created_at: chrono::Utc::now(),
    };

    let acc_primary = make_acc("acc_primary", true); // read-only primary; pool accounts should be used
    let acc_w1 = make_acc("acc_w1", false);
    let acc_w2 = make_acc("acc_w2", false);
    db.upsert_account(&acc_primary).await.unwrap();
    db.upsert_account(&acc_w1).await.unwrap();
    db.upsert_account(&acc_w2).await.unwrap();

    let pool = AccountPool {
        id: "pool_copy_w".into(),
        name: "CopyWritePool".into(),
        description: String::new(),
        account_ids: vec![acc_w1.id.clone(), acc_w2.id.clone()],
        strategy: PoolScheduleStrategy::LeastInflight,
        max_concurrency: 8,
        cooldown_base_secs: 5,
        created_at: chrono::Utc::now(),
    };
    db.upsert_pool(&pool).await.unwrap();

    let dst_drive = DriveRecord {
        drive_id: "drv_dst".into(),
        drive_name: "DstDrive".into(),
        account_id: acc_primary.id.clone(),
        watch_account_id: String::new(),
        pool_id: pool.id.clone(),
        pull_concurrency_mode: "auto".into(),
        pull_concurrency: 0,
        pull_stream_cap: 0,
        pull_calibrated_at: None,
        remark: String::new(),
        is_team_drive: true,
        start_page_token: String::new(),
        watch_channel_id: String::new(),
        watch_resource_id: String::new(),
        watch_expiration: None,
        last_full_sync_at: None,
        last_inc_sync_at: None,
        total_nodes: 0,
    };
    db.upsert_drive(&dst_drive).await.unwrap();

    // Seed 3-level source tree in SQLite: root -> 8 level-1 dirs -> 8 level-2 dirs -> 16 files.
    let src_root = CloudNode {
        id: "src_root".into(),
        drive_id: "drv_src".into(),
        parent_id: "drv_src".into(),
        name: "MediaPack".into(),
        is_dir: true,
        size: 0,
        mime_type: "application/vnd.google-apps.folder".into(),
        md5_checksum: String::new(),
        modified_time: 0,
        trashed: false,
        shortcut_target_id: String::new(),
        shortcut_target_mime: String::new(),
    };
    db.upsert_node(&src_root).await.unwrap();

    for i in 0..8usize {
        let l1_id = format!("src_l1_{}", i);
        db.upsert_node(&CloudNode {
            id: l1_id.clone(),
            drive_id: "drv_src".into(),
            parent_id: src_root.id.clone(),
            name: format!("Show_{}", i),
            is_dir: true,
            size: 0,
            mime_type: "application/vnd.google-apps.folder".into(),
            md5_checksum: String::new(),
            modified_time: 0,
            trashed: false,
            shortcut_target_id: String::new(),
            shortcut_target_mime: String::new(),
        })
        .await
        .unwrap();

        let l2_id = format!("src_l2_{}", i);
        db.upsert_node(&CloudNode {
            id: l2_id.clone(),
            drive_id: "drv_src".into(),
            parent_id: l1_id,
            name: "Season 1".into(),
            is_dir: true,
            size: 0,
            mime_type: "application/vnd.google-apps.folder".into(),
            md5_checksum: String::new(),
            modified_time: 0,
            trashed: false,
            shortcut_target_id: String::new(),
            shortcut_target_mime: String::new(),
        })
        .await
        .unwrap();

        for j in 0..2usize {
            db.upsert_node(&CloudNode {
                id: format!("src_f_{}_{}", i, j),
                drive_id: "drv_src".into(),
                parent_id: l2_id.clone(),
                name: format!("E{:02}.mkv", j + 1),
                is_dir: false,
                size: 1024,
                mime_type: "video/x-matroska".into(),
                md5_checksum: String::new(),
                modified_time: 0,
                trashed: false,
                shortcut_target_id: String::new(),
                shortcut_target_mime: String::new(),
            })
            .await
            .unwrap();
        }
    }

    // Mock Google Drive API tracking concurrency, parent-before-child ordering, and account distribution.
    let in_flight = Arc::new(AtomicUsize::new(0));
    let max_in_flight = Arc::new(AtomicUsize::new(0));
    let next_id = Arc::new(AtomicUsize::new(1));
    let created_ids = Arc::new(Mutex::new(HashSet::from(["dst_parent".to_string()])));
    let parent_order_violations = Arc::new(AtomicUsize::new(0));
    let seen_tokens = Arc::new(Mutex::new(HashSet::<String>::new()));

    let app = Router::new()
        .route(
            "/files",
            post({
                let cur = in_flight.clone();
                let mx = max_in_flight.clone();
                let seq = next_id.clone();
                let known = created_ids.clone();
                let violations = parent_order_violations.clone();
                let tokens = seen_tokens.clone();
                move |headers: HeaderMap, Json(body): Json<serde_json::Value>| {
                    let cur = cur.clone();
                    let mx = mx.clone();
                    let seq = seq.clone();
                    let known = known.clone();
                    let violations = violations.clone();
                    let tokens = tokens.clone();
                    async move {
                        let now = cur.fetch_add(1, Ordering::SeqCst) + 1;
                        mx.fetch_max(now, Ordering::SeqCst);
                        if let Some(auth) = headers
                            .get(axum::http::header::AUTHORIZATION)
                            .and_then(|v| v.to_str().ok())
                        {
                            tokens.lock().insert(auth.to_string());
                        }
                        let parent = body["parents"][0].as_str().unwrap_or("").to_string();
                        if !known.lock().contains(&parent) {
                            violations.fetch_add(1, Ordering::SeqCst);
                        }
                        tokio::time::sleep(Duration::from_millis(45)).await;
                        let id = format!("dst_dir_{}", seq.fetch_add(1, Ordering::SeqCst));
                        known.lock().insert(id.clone());
                        cur.fetch_sub(1, Ordering::SeqCst);
                        (
                            StatusCode::OK,
                            Json(serde_json::json!({
                                "id": id,
                                "name": body["name"],
                                "parents": [parent],
                                "mimeType": "application/vnd.google-apps.folder",
                                "size": "0"
                            })),
                        )
                    }
                }
            }),
        )
        .route(
            "/files/:id/copy",
            post({
                let cur = in_flight.clone();
                let mx = max_in_flight.clone();
                let seq = next_id.clone();
                let known = created_ids.clone();
                let violations = parent_order_violations.clone();
                let tokens = seen_tokens.clone();
                move |AxumPath(_src_id): AxumPath<String>,
                      headers: HeaderMap,
                      Json(body): Json<serde_json::Value>| {
                    let cur = cur.clone();
                    let mx = mx.clone();
                    let seq = seq.clone();
                    let known = known.clone();
                    let violations = violations.clone();
                    let tokens = tokens.clone();
                    async move {
                        let now = cur.fetch_add(1, Ordering::SeqCst) + 1;
                        mx.fetch_max(now, Ordering::SeqCst);
                        if let Some(auth) = headers
                            .get(axum::http::header::AUTHORIZATION)
                            .and_then(|v| v.to_str().ok())
                        {
                            tokens.lock().insert(auth.to_string());
                        }
                        let parent = body["parents"][0].as_str().unwrap_or("").to_string();
                        if !known.lock().contains(&parent) {
                            violations.fetch_add(1, Ordering::SeqCst);
                        }
                        tokio::time::sleep(Duration::from_millis(45)).await;
                        let id = format!("dst_file_{}", seq.fetch_add(1, Ordering::SeqCst));
                        cur.fetch_sub(1, Ordering::SeqCst);
                        (
                            StatusCode::OK,
                            Json(serde_json::json!({
                                "id": id,
                                "name": body["name"],
                                "parents": [parent],
                                "mimeType": "video/x-matroska",
                                "size": "1024"
                            })),
                        )
                    }
                }
            }),
        );

    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    let srv_handle = tokio::spawn(async move {
        let _ = axum::serve(listener, app).await;
    });

    let gdrive = crate::gdrive::GoogleDriveHub::new("", 200.0).unwrap();
    gdrive.set_test_drive_api_base(format!("http://{}", addr));
    gdrive.seed_test_access_token(&acc_w1.id, "tok_w1");
    gdrive.seed_test_access_token(&acc_w2.id, "tok_w2");
    let dispatcher = crate::integrations::IntegrationDispatcher::new().unwrap();
    let coord = SyncCoordinator::new(db, gdrive, dispatcher);

    let expected_stream_cap = crate::gdrive::auto_cloud_write_streams(2, 0);
    let t0 = Instant::now();
    let (copied, new_root) =
        copy_cloud_folder_recursive(&coord, &dst_drive, &acc_primary, &src_root, "dst_parent")
            .await
            .unwrap();
    let elapsed = t0.elapsed();
    srv_handle.abort();

    assert_eq!(copied, 33, "expected 1 root + 8 L1 + 8 L2 + 16 files = 33");
    assert_eq!(new_root.name, "MediaPack");
    assert_eq!(
        parent_order_violations.load(Ordering::SeqCst),
        0,
        "every folder and file must reference an already-created parent"
    );
    let peak = max_in_flight.load(Ordering::SeqCst);
    assert!(
        peak > 1,
        "expected parallel folder/file writes, peak={}",
        peak
    );
    assert!(
        peak <= expected_stream_cap,
        "peak in-flight {} exceeded auto_cloud_write_streams(2, 0) = {}",
        peak,
        expected_stream_cap
    );
    assert!(
        elapsed < Duration::from_millis(1000),
        "pooled parallel copy should finish much faster than serial (~1.48s), took {:?}",
        elapsed
    );
    {
        let tokens = seen_tokens.lock();
        assert!(
            tokens.contains("Bearer tok_w1") && tokens.contains("Bearer tok_w2"),
            "writes must be distributed across both write-pool accounts, saw: {:?}",
            *tokens
        );
    }

    let persisted = coord
        .db
        .list_subtree_files_with_rel_path(&dst_drive.drive_id, &new_root.id)
        .await
        .unwrap();
    assert_eq!(
        persisted.len(),
        32,
        "expected 32 descendant nodes persisted in SQLite"
    );
}

#[tokio::test]
async fn test_copy_cloud_folder_recursive_respects_read_only_primary_account() {
    let tmp = tempfile::tempdir().unwrap();
    let db = crate::db::Database::open(&tmp.path().join("fm_ro_copy.db")).unwrap();

    let acc_ro = GoogleAccount {
        id: "acc_ro".into(),
        name: "ReadOnlyPrimary".into(),
        email: "ro@example.com".into(),
        auth_type: GoogleAuthType::OAuth,
        client_id: "cid".into(),
        client_secret: "csec".into(),
        refresh_token: "rt".into(),
        sa_private_key: String::new(),
        sa_project_id: String::new(),
        sa_token_uri: String::new(),
        oauth_scopes: String::new(),
        qps_limit: Some(10.0),
        enabled: true,
        read_only_lock: true,
        created_at: chrono::Utc::now(),
    };
    db.upsert_account(&acc_ro).await.unwrap();

    let dst_drive = DriveRecord {
        drive_id: "drv_ro".into(),
        drive_name: "RODrive".into(),
        account_id: acc_ro.id.clone(),
        watch_account_id: String::new(),
        pool_id: String::new(),
        pull_concurrency_mode: "auto".into(),
        pull_concurrency: 0,
        pull_stream_cap: 0,
        pull_calibrated_at: None,
        remark: String::new(),
        is_team_drive: true,
        start_page_token: "1".into(),
        watch_channel_id: String::new(),
        watch_resource_id: String::new(),
        watch_expiration: None,
        last_full_sync_at: None,
        last_inc_sync_at: None,
        total_nodes: 0,
    };
    db.upsert_drive(&dst_drive).await.unwrap();

    let src_root = CloudNode {
        id: "src_root_ro".into(),
        drive_id: "drv_src".into(),
        parent_id: "drv_src".into(),
        name: "Protected".into(),
        is_dir: true,
        size: 0,
        mime_type: "application/vnd.google-apps.folder".into(),
        md5_checksum: String::new(),
        modified_time: 0,
        trashed: false,
        shortcut_target_id: String::new(),
        shortcut_target_mime: String::new(),
    };

    let coord = SyncCoordinator::new(
        db,
        crate::gdrive::GoogleDriveHub::new("", 10.0).unwrap(),
        crate::integrations::IntegrationDispatcher::new().unwrap(),
    );
    let err = copy_cloud_folder_recursive(&coord, &dst_drive, &acc_ro, &src_root, "dst_parent")
        .await
        .unwrap_err();
    assert!(
        err.to_string().contains("无可用可写账号"),
        "expected read-only protection error, got: {}",
        err
    );
}

#[tokio::test]
async fn test_copy_cloud_folder_recursive_cross_drive_filters_source_read_roles() {
    use axum::{
        extract::Path as AxumPath,
        http::{HeaderMap, StatusCode},
        routing::post,
        Json, Router,
    };
    use parking_lot::Mutex;
    use std::collections::HashSet;
    use std::sync::atomic::{AtomicUsize, Ordering};

    let tmp = tempfile::tempdir().unwrap();
    let db = crate::db::Database::open(&tmp.path().join("fm_xdrive_roles.db")).unwrap();

    let make_acc = |id: &str| GoogleAccount {
        id: id.into(),
        name: id.into(),
        email: format!("{}@example.com", id),
        auth_type: GoogleAuthType::OAuth,
        client_id: "cid".into(),
        client_secret: "csec".into(),
        refresh_token: "rt".into(),
        sa_private_key: String::new(),
        sa_project_id: String::new(),
        sa_token_uri: String::new(),
        oauth_scopes: String::new(),
        qps_limit: Some(200.0),
        enabled: true,
        read_only_lock: false,
        created_at: chrono::Utc::now(),
    };

    let acc_no_src = make_acc("acc_no_src");
    let acc_has_src = make_acc("acc_has_src");
    db.upsert_account(&acc_no_src).await.unwrap();
    db.upsert_account(&acc_has_src).await.unwrap();

    let pool = AccountPool {
        id: "pool_xdrive".into(),
        name: "XDrivePool".into(),
        description: String::new(),
        account_ids: vec![acc_no_src.id.clone(), acc_has_src.id.clone()],
        strategy: PoolScheduleStrategy::RoundRobin,
        max_concurrency: 4,
        cooldown_base_secs: 5,
        created_at: chrono::Utc::now(),
    };
    db.upsert_pool(&pool).await.unwrap();

    let dst_drive = DriveRecord {
        drive_id: "drv_dst".into(),
        drive_name: "DstDrive".into(),
        account_id: acc_no_src.id.clone(),
        watch_account_id: String::new(),
        pool_id: pool.id.clone(),
        pull_concurrency_mode: "auto".into(),
        pull_concurrency: 0,
        pull_stream_cap: 0,
        pull_calibrated_at: None,
        remark: String::new(),
        is_team_drive: true,
        start_page_token: "1".into(),
        watch_channel_id: String::new(),
        watch_resource_id: String::new(),
        watch_expiration: None,
        last_full_sync_at: None,
        last_inc_sync_at: None,
        total_nodes: 0,
    };
    db.upsert_drive(&dst_drive).await.unwrap();

    // acc_no_src cannot read drv_src; acc_has_src can read drv_src.
    db.upsert_account_drive_role(&crate::models::AccountDriveRole {
        account_id: acc_no_src.id.clone(),
        drive_id: "drv_src".into(),
        role: "no_access".into(),
        can_read: false,
        can_upload: false,
        can_trash_move: false,
        error: String::new(),
        checked_at: chrono::Utc::now(),
    })
    .await
    .unwrap();
    db.upsert_account_drive_role(&crate::models::AccountDriveRole {
        account_id: acc_has_src.id.clone(),
        drive_id: "drv_src".into(),
        role: "reader".into(),
        can_read: true,
        can_upload: false,
        can_trash_move: false,
        error: String::new(),
        checked_at: chrono::Utc::now(),
    })
    .await
    .unwrap();

    let src_root = CloudNode {
        id: "src_root".into(),
        drive_id: "drv_src".into(),
        parent_id: "drv_src".into(),
        name: "CrossDriveFolder".into(),
        is_dir: true,
        size: 0,
        mime_type: "application/vnd.google-apps.folder".into(),
        md5_checksum: String::new(),
        modified_time: 0,
        trashed: false,
        shortcut_target_id: String::new(),
        shortcut_target_mime: String::new(),
    };
    db.upsert_node(&src_root).await.unwrap();
    for i in 0..4usize {
        db.upsert_node(&CloudNode {
            id: format!("src_f_{}", i),
            drive_id: "drv_src".into(),
            parent_id: src_root.id.clone(),
            name: format!("movie_{}.mkv", i),
            is_dir: false,
            size: 512,
            mime_type: "video/x-matroska".into(),
            md5_checksum: String::new(),
            modified_time: 0,
            trashed: false,
            shortcut_target_id: String::new(),
            shortcut_target_mime: String::new(),
        })
        .await
        .unwrap();
    }

    let copy_tokens = Arc::new(Mutex::new(HashSet::<String>::new()));
    let folder_calls = Arc::new(AtomicUsize::new(0));
    let seq = Arc::new(AtomicUsize::new(1));

    let app = Router::new()
        .route(
            "/files",
            post({
                let fc = folder_calls.clone();
                let seq = seq.clone();
                move |Json(body): Json<serde_json::Value>| {
                    let fc = fc.clone();
                    let seq = seq.clone();
                    async move {
                        fc.fetch_add(1, Ordering::SeqCst);
                        let id = format!("dst_dir_{}", seq.fetch_add(1, Ordering::SeqCst));
                        let parent = body["parents"][0].as_str().unwrap_or("").to_string();
                        (
                            StatusCode::OK,
                            Json(serde_json::json!({
                                "id": id,
                                "name": body["name"],
                                "parents": [parent],
                                "mimeType": "application/vnd.google-apps.folder",
                                "size": "0"
                            })),
                        )
                    }
                }
            }),
        )
        .route(
            "/files/:id/copy",
            post({
                let tokens = copy_tokens.clone();
                let seq = seq.clone();
                move |AxumPath(_src_id): AxumPath<String>,
                      headers: HeaderMap,
                      Json(body): Json<serde_json::Value>| {
                    let tokens = tokens.clone();
                    let seq = seq.clone();
                    async move {
                        let auth = headers
                            .get(axum::http::header::AUTHORIZATION)
                            .and_then(|v| v.to_str().ok())
                            .unwrap_or("")
                            .to_string();
                        tokens.lock().insert(auth.clone());
                        if auth == "Bearer tok_no_src" {
                            return (
                                StatusCode::NOT_FOUND,
                                Json(serde_json::json!({"error": {"code": 404, "message": "File not found"}})),
                            );
                        }
                        let id = format!("dst_file_{}", seq.fetch_add(1, Ordering::SeqCst));
                        let parent = body["parents"][0].as_str().unwrap_or("").to_string();
                        (
                            StatusCode::OK,
                            Json(serde_json::json!({
                                "id": id,
                                "name": body["name"],
                                "parents": [parent],
                                "mimeType": "video/x-matroska",
                                "size": "512"
                            })),
                        )
                    }
                }
            }),
        );

    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    let srv_handle = tokio::spawn(async move {
        let _ = axum::serve(listener, app).await;
    });

    let gdrive = crate::gdrive::GoogleDriveHub::new("", 200.0).unwrap();
    gdrive.set_test_drive_api_base(format!("http://{}", addr));
    gdrive.seed_test_access_token(&acc_no_src.id, "tok_no_src");
    gdrive.seed_test_access_token(&acc_has_src.id, "tok_has_src");
    let coord = SyncCoordinator::new(
        db,
        gdrive,
        crate::integrations::IntegrationDispatcher::new().unwrap(),
    );

    let (copied, _) =
        copy_cloud_folder_recursive(&coord, &dst_drive, &acc_no_src, &src_root, "dst_parent")
            .await
            .unwrap();
    assert_eq!(copied, 5, "expected 1 root folder + 4 files copied");
    {
        let tokens = copy_tokens.lock();
        assert!(
            !tokens.contains("Bearer tok_no_src"),
            "account with cached can_read=false on src_drive must not be used for copy_file, saw: {:?}",
            *tokens
        );
        assert!(tokens.contains("Bearer tok_has_src"));
    }

    // Now mark acc_has_src as no_access on drv_src too: copy must bail before creating root folder.
    coord
        .db
        .upsert_account_drive_role(&crate::models::AccountDriveRole {
            account_id: acc_has_src.id.clone(),
            drive_id: "drv_src".into(),
            role: "no_access".into(),
            can_read: false,
            can_upload: false,
            can_trash_move: false,
            error: String::new(),
            checked_at: chrono::Utc::now(),
        })
        .await
        .unwrap();
    let before_folders = folder_calls.load(Ordering::SeqCst);
    let err = copy_cloud_folder_recursive(&coord, &dst_drive, &acc_no_src, &src_root, "dst_parent")
        .await
        .unwrap_err();
    srv_handle.abort();
    assert!(
        err.to_string().contains("读取权限"),
        "expected missing source read permission error, got: {}",
        err
    );
    assert_eq!(
        folder_calls.load(Ordering::SeqCst),
        before_folders,
        "must fail fast before creating orphaned destination folder when no account can read src_drive"
    );
}

#[tokio::test]
async fn test_copy_cloud_folder_recursive_403_404_does_not_poison_dst_drive_pool() {
    use axum::{
        extract::Path as AxumPath,
        http::{HeaderMap, StatusCode},
        routing::post,
        Json, Router,
    };
    use std::sync::atomic::{AtomicUsize, Ordering};

    let tmp = tempfile::tempdir().unwrap();
    let db = crate::db::Database::open(&tmp.path().join("fm_no_poison.db")).unwrap();

    let make_acc = |id: &str| GoogleAccount {
        id: id.into(),
        name: id.into(),
        email: format!("{}@example.com", id),
        auth_type: GoogleAuthType::OAuth,
        client_id: "cid".into(),
        client_secret: "csec".into(),
        refresh_token: "rt".into(),
        sa_private_key: String::new(),
        sa_project_id: String::new(),
        sa_token_uri: String::new(),
        oauth_scopes: String::new(),
        qps_limit: Some(200.0),
        enabled: true,
        read_only_lock: false,
        created_at: chrono::Utc::now(),
    };

    let acc_w1 = make_acc("acc_w1");
    let acc_w2 = make_acc("acc_w2");
    db.upsert_account(&acc_w1).await.unwrap();
    db.upsert_account(&acc_w2).await.unwrap();

    let pool = AccountPool {
        id: "pool_no_poison".into(),
        name: "NoPoisonPool".into(),
        description: String::new(),
        account_ids: vec![acc_w1.id.clone(), acc_w2.id.clone()],
        strategy: PoolScheduleStrategy::Failover,
        max_concurrency: 4,
        cooldown_base_secs: 5,
        created_at: chrono::Utc::now(),
    };
    db.upsert_pool(&pool).await.unwrap();

    let dst_drive = DriveRecord {
        drive_id: "drv_dst".into(),
        drive_name: "DstDrive".into(),
        account_id: acc_w1.id.clone(),
        watch_account_id: String::new(),
        pool_id: pool.id.clone(),
        pull_concurrency_mode: "auto".into(),
        pull_concurrency: 0,
        pull_stream_cap: 0,
        pull_calibrated_at: None,
        remark: String::new(),
        is_team_drive: true,
        start_page_token: String::new(),
        watch_channel_id: String::new(),
        watch_resource_id: String::new(),
        watch_expiration: None,
        last_full_sync_at: None,
        last_inc_sync_at: None,
        total_nodes: 0,
    };
    db.upsert_drive(&dst_drive).await.unwrap();

    let src_root = CloudNode {
        id: "src_root".into(),
        drive_id: "drv_src".into(),
        parent_id: "drv_src".into(),
        name: "PartialCopy".into(),
        is_dir: true,
        size: 0,
        mime_type: "application/vnd.google-apps.folder".into(),
        md5_checksum: String::new(),
        modified_time: 0,
        trashed: false,
        shortcut_target_id: String::new(),
        shortcut_target_mime: String::new(),
    };
    db.upsert_node(&src_root).await.unwrap();
    // One file fails with 403 on acc_w1 (unreadable cross-drive source) and succeeds on acc_w2;
    // another file returns 404 for all accounts (stale externally deleted source file).
    db.upsert_node(&CloudNode {
        id: "src_f_ok".into(),
        drive_id: "drv_src".into(),
        parent_id: src_root.id.clone(),
        name: "ok.mkv".into(),
        is_dir: false,
        size: 256,
        mime_type: "video/x-matroska".into(),
        md5_checksum: String::new(),
        modified_time: 0,
        trashed: false,
        shortcut_target_id: String::new(),
        shortcut_target_mime: String::new(),
    })
    .await
    .unwrap();
    db.upsert_node(&CloudNode {
        id: "src_f_stale_404".into(),
        drive_id: "drv_src".into(),
        parent_id: src_root.id.clone(),
        name: "deleted.mkv".into(),
        is_dir: false,
        size: 256,
        mime_type: "video/x-matroska".into(),
        md5_checksum: String::new(),
        modified_time: 0,
        trashed: false,
        shortcut_target_id: String::new(),
        shortcut_target_mime: String::new(),
    })
    .await
    .unwrap();

    let seq = Arc::new(AtomicUsize::new(1));
    let app = Router::new()
        .route(
            "/files",
            post({
                let seq = seq.clone();
                move |Json(body): Json<serde_json::Value>| {
                    let seq = seq.clone();
                    async move {
                        let id = format!("dst_dir_{}", seq.fetch_add(1, Ordering::SeqCst));
                        let parent = body["parents"][0].as_str().unwrap_or("").to_string();
                        (
                            StatusCode::OK,
                            Json(serde_json::json!({
                                "id": id,
                                "name": body["name"],
                                "parents": [parent],
                                "mimeType": "application/vnd.google-apps.folder",
                                "size": "0"
                            })),
                        )
                    }
                }
            }),
        )
        .route(
            "/files/:id/copy",
            post({
                let seq = seq.clone();
                move |AxumPath(src_id): AxumPath<String>,
                      headers: HeaderMap,
                      Json(body): Json<serde_json::Value>| {
                    let seq = seq.clone();
                    async move {
                        let auth = headers
                            .get(axum::http::header::AUTHORIZATION)
                            .and_then(|v| v.to_str().ok())
                            .unwrap_or("");
                        if src_id == "src_f_stale_404" {
                            return (
                                StatusCode::NOT_FOUND,
                                Json(serde_json::json!({
                                    "error": {"code": 404, "message": "File not found: src_f_stale_404"}
                                })),
                            );
                        }
                        if auth == "Bearer tok_w1" {
                            return (
                                StatusCode::FORBIDDEN,
                                Json(serde_json::json!({
                                    "error": {"code": 403, "message": "insufficientFilePermissions"}
                                })),
                            );
                        }
                        let id = format!("dst_file_{}", seq.fetch_add(1, Ordering::SeqCst));
                        let parent = body["parents"][0].as_str().unwrap_or("").to_string();
                        (
                            StatusCode::OK,
                            Json(serde_json::json!({
                                "id": id,
                                "name": body["name"],
                                "parents": [parent],
                                "mimeType": "video/x-matroska",
                                "size": "256"
                            })),
                        )
                    }
                }
            }),
        );

    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    let srv_handle = tokio::spawn(async move {
        let _ = axum::serve(listener, app).await;
    });

    let gdrive = crate::gdrive::GoogleDriveHub::new("", 200.0).unwrap();
    gdrive.set_test_drive_api_base(format!("http://{}", addr));
    gdrive.seed_test_access_token(&acc_w1.id, "tok_w1");
    gdrive.seed_test_access_token(&acc_w2.id, "tok_w2");
    let coord = SyncCoordinator::new(
        db,
        gdrive,
        crate::integrations::IntegrationDispatcher::new().unwrap(),
    );

    let err = copy_cloud_folder_recursive(&coord, &dst_drive, &acc_w1, &src_root, "dst_parent")
        .await
        .unwrap_err();
    assert!(
        err.to_string().contains("404"),
        "expected 404 error from stale source file, got: {}",
        err
    );

    // Both healthy dst_drive accounts must NOT have drv_dst in denied_drives.
    let snaps = coord
        .gdrive
        .get_account_health_snapshots(&[acc_w1.clone(), acc_w2.clone()]);
    for snap in &snaps {
        assert!(
            !snap.denied_drives.contains(&dst_drive.drive_id),
            "account {} must NOT be poisoned in denied_drives for {} after copy_file 403/404: {:?}",
            snap.account_id,
            dst_drive.drive_id,
            snap.denied_drives
        );
    }

    // Confirm subsequent write operations on dst_drive still succeed with acc_w1 and acc_w2.
    let follow_up = coord
        .gdrive
        .create_folder_pooled(
            std::slice::from_ref(&acc_w1),
            "write:pool_no_poison",
            PoolScheduleStrategy::Failover,
            5,
            &dst_drive.drive_id,
            "dst_parent",
            "StillWritable",
        )
        .await;
    srv_handle.abort();
    assert!(
        follow_up.is_ok(),
        "acc_w1 must remain usable for dst_drive writes after copy_file 403/404: {:?}",
        follow_up
    );

    // Confirm the succeeded file copy (ok.mkv) was drained and persisted to SQLite despite the 404 on deleted.mkv.
    let dst_nodes = coord
        .db
        .list_subtree_files_with_rel_path(&dst_drive.drive_id, "dst_dir_1")
        .await
        .unwrap();
    assert!(
        dst_nodes.iter().any(|(n, _)| n.name == "ok.mkv"),
        "already-succeeded copy ok.mkv should be persisted in SQLite before returning error"
    );
}

#[test]
fn test_effective_download_streams_caps_large_batches_and_bounds_by_jobs() {
    use super::bridge::effective_download_streams;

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
    use super::cloud_copy::filter_accounts_by_source_roles;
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
    use super::cloud_copy::partition_ready_folder_level;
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

#[tokio::test]
async fn test_execute_local_move_item_cross_fs_fallback_file_dir_and_symlink() {
    use super::super::security::collect_allowed_local_roots;
    use super::local::{execute_local_move_item_with_rename, LocalTransferItem};
    use std::ffi::OsString;

    let tmp = tempfile::tempdir().unwrap();
    let data_dir = tmp.path().join("data");
    let root = tmp.path().join("media");
    let src_dir = root.join("src");
    let dst_dir = root.join("dst");
    std::fs::create_dir_all(&data_dir).unwrap();
    std::fs::create_dir_all(&src_dir).unwrap();
    std::fs::create_dir_all(&dst_dir).unwrap();

    let db = Database::open(&data_dir.join("cross_fs_move.db")).unwrap();
    let mut cfg = db.load_config().unwrap();
    cfg.logging.log_save_enabled = false;
    cfg.file_manager_roots.push(FileManagerRoot {
        id: "r-media".into(),
        name: "Media".into(),
        path: root.to_string_lossy().to_string(),
    });
    db.save_config(&cfg).await.unwrap();
    let gdrive = crate::gdrive::GoogleDriveHub::new("", 4.0).unwrap();
    let dispatcher = crate::integrations::IntegrationDispatcher::new().unwrap();
    let coord = SyncCoordinator::new(db, gdrive, dispatcher);
    coord.update_logging_config(cfg.logging.clone());
    let allowed_roots = collect_allowed_local_roots(&coord).await.unwrap();

    // Regular file fallback when std::fs::rename returns a cross-device error
    let src_file = src_dir.join("movie.strm");
    let dst_file = dst_dir.join("movie.strm");
    std::fs::write(&src_file, "http://127.0.0.1/movie.mkv").unwrap();
    let file_item = LocalTransferItem {
        raw: src_file.to_string_lossy().to_string(),
        src: src_file.clone(),
        dst: dst_file.clone(),
        fname: OsString::from("movie.strm"),
    };
    let mut out = FmOpResult {
        succeeded: 0,
        failed: 0,
        messages: Vec::new(),
        errors: Vec::new(),
    };
    execute_local_move_item_with_rename(
        &coord,
        &file_item,
        false,
        &allowed_roots,
        &mut out,
        |_, _| Err(std::io::Error::other("simulated EXDEV")),
    );
    assert_eq!(out.succeeded, 1, "errors: {:?}", out.errors);
    assert_eq!(out.failed, 0);
    assert!(
        !src_file.exists(),
        "source file must be removed after fallback copy"
    );
    assert_eq!(
        std::fs::read_to_string(&dst_file).unwrap(),
        "http://127.0.0.1/movie.mkv"
    );

    // Nested directory fallback
    let src_nested = src_dir.join("Season01");
    std::fs::create_dir_all(src_nested.join("extras")).unwrap();
    std::fs::write(src_nested.join("ep01.nfo"), "<episodedetails/>").unwrap();
    std::fs::write(src_nested.join("extras").join("note.txt"), "bonus").unwrap();
    let dst_nested = dst_dir.join("Season01");
    let dir_item = LocalTransferItem {
        raw: src_nested.to_string_lossy().to_string(),
        src: src_nested.clone(),
        dst: dst_nested.clone(),
        fname: OsString::from("Season01"),
    };
    execute_local_move_item_with_rename(
        &coord,
        &dir_item,
        true,
        &allowed_roots,
        &mut out,
        |_, _| Err(std::io::Error::other("simulated EXDEV")),
    );
    assert_eq!(out.succeeded, 2, "errors: {:?}", out.errors);
    assert_eq!(out.failed, 0);
    assert!(
        !src_nested.exists(),
        "source directory must be removed after fallback copy"
    );
    assert_eq!(
        std::fs::read_to_string(dst_nested.join("ep01.nfo")).unwrap(),
        "<episodedetails/>"
    );
    assert_eq!(
        std::fs::read_to_string(dst_nested.join("extras").join("note.txt")).unwrap(),
        "bonus"
    );

    // Confined symlink fallback must unlink only the symlink and preserve its target
    #[cfg(unix)]
    {
        use std::os::unix::fs::symlink;
        let target_file = root.join("real_target.txt");
        std::fs::write(&target_file, "KEEP_ME_INTACT").unwrap();
        let src_link = src_dir.join("linked_copy.txt");
        symlink(&target_file, &src_link).unwrap();
        let dst_link = dst_dir.join("linked_copy.txt");
        let link_item = LocalTransferItem {
            raw: src_link.to_string_lossy().to_string(),
            src: src_link.clone(),
            dst: dst_link.clone(),
            fname: OsString::from("linked_copy.txt"),
        };
        execute_local_move_item_with_rename(
            &coord,
            &link_item,
            false,
            &allowed_roots,
            &mut out,
            |_, _| Err(std::io::Error::other("simulated EXDEV")),
        );
        assert_eq!(out.succeeded, 3, "errors: {:?}", out.errors);
        assert_eq!(out.failed, 0);
        assert!(
            std::fs::symlink_metadata(&src_link).is_err(),
            "symlink entry must be removed after fallback move"
        );
        assert_eq!(
            std::fs::read_to_string(&target_file).unwrap(),
            "KEEP_ME_INTACT",
            "underlying target file must remain intact"
        );
        assert_eq!(
            std::fs::read_to_string(&dst_link).unwrap(),
            "KEEP_ME_INTACT"
        );
    }
}

#[tokio::test]
async fn test_bulk_same_drive_move_20_items_pooled_concurrent_and_batched_db() {
    use axum::{
        extract::Path as AxumPath,
        http::{HeaderMap, StatusCode},
        routing::patch,
        Json, Router,
    };
    use parking_lot::Mutex;
    use std::collections::HashSet;
    use std::sync::atomic::{AtomicUsize, Ordering};
    use std::time::{Duration, Instant};

    let tmp = tempfile::tempdir().unwrap();
    let db = Database::open(&tmp.path().join("fm_bulk_move_20.db")).unwrap();

    let make_acc = |id: &str, read_only: bool| GoogleAccount {
        id: id.into(),
        name: id.into(),
        email: format!("{}@example.com", id),
        auth_type: GoogleAuthType::OAuth,
        client_id: "cid".into(),
        client_secret: "csec".into(),
        refresh_token: "rt".into(),
        sa_private_key: String::new(),
        sa_project_id: String::new(),
        sa_token_uri: String::new(),
        oauth_scopes: String::new(),
        qps_limit: Some(200.0),
        enabled: true,
        read_only_lock: read_only,
        created_at: chrono::Utc::now(),
    };

    let acc_primary = make_acc("acc_primary", true);
    let acc_w1 = make_acc("acc_w1", false);
    let acc_w2 = make_acc("acc_w2", false);
    db.upsert_account(&acc_primary).await.unwrap();
    db.upsert_account(&acc_w1).await.unwrap();
    db.upsert_account(&acc_w2).await.unwrap();

    let pool = AccountPool {
        id: "pool_move_20".into(),
        name: "MovePool20".into(),
        description: String::new(),
        account_ids: vec![acc_w1.id.clone(), acc_w2.id.clone()],
        strategy: PoolScheduleStrategy::LeastInflight,
        max_concurrency: 8,
        cooldown_base_secs: 5,
        created_at: chrono::Utc::now(),
    };
    db.upsert_pool(&pool).await.unwrap();

    let drive = DriveRecord {
        drive_id: "drv_mv20".into(),
        drive_name: "MoveDrive20".into(),
        account_id: acc_primary.id.clone(),
        watch_account_id: String::new(),
        pool_id: pool.id.clone(),
        pull_concurrency_mode: "auto".into(),
        pull_concurrency: 0,
        pull_stream_cap: 0,
        pull_calibrated_at: None,
        remark: String::new(),
        is_team_drive: true,
        start_page_token: String::new(),
        watch_channel_id: String::new(),
        watch_resource_id: String::new(),
        watch_expiration: None,
        last_full_sync_at: None,
        last_inc_sync_at: None,
        total_nodes: 0,
    };
    db.upsert_drive(&drive).await.unwrap();

    let make_node = |id: &str, parent_id: &str, name: &str, is_dir: bool| CloudNode {
        id: id.into(),
        drive_id: "drv_mv20".into(),
        parent_id: parent_id.into(),
        name: name.into(),
        mime_type: if is_dir {
            "application/vnd.google-apps.folder".into()
        } else {
            "video/x-matroska".into()
        },
        is_dir,
        size: if is_dir { 0 } else { 2048 },
        md5_checksum: String::new(),
        modified_time: 1,
        shortcut_target_id: String::new(),
        shortcut_target_mime: String::new(),
        trashed: false,
    };

    let mut nodes = vec![
        make_node("dir_src", "drv_mv20", "Src", true),
        make_node("dir_dst", "drv_mv20", "Dst", true),
    ];
    let mut item_ids = Vec::with_capacity(20);
    for i in 0..20usize {
        let fid = format!("mv20_file_{:02}", i);
        nodes.push(make_node(
            &fid,
            "dir_src",
            &format!("Ep{:02}.mkv", i),
            false,
        ));
        item_ids.push(fid);
    }
    db.replace_drive_tree(&drive, &nodes).await.unwrap();

    let in_flight = Arc::new(AtomicUsize::new(0));
    let max_in_flight = Arc::new(AtomicUsize::new(0));
    let seen_tokens = Arc::new(Mutex::new(HashSet::<String>::new()));

    let app = Router::new().route(
        "/drive/v3/files/:id",
        patch({
            let cur = in_flight.clone();
            let mx = max_in_flight.clone();
            let tokens = seen_tokens.clone();
            move |AxumPath(id): AxumPath<String>, headers: HeaderMap| {
                let cur = cur.clone();
                let mx = mx.clone();
                let tokens = tokens.clone();
                async move {
                    let now = cur.fetch_add(1, Ordering::SeqCst) + 1;
                    mx.fetch_max(now, Ordering::SeqCst);
                    if let Some(auth) = headers
                        .get(axum::http::header::AUTHORIZATION)
                        .and_then(|v| v.to_str().ok())
                    {
                        tokens.lock().insert(auth.to_string());
                    }
                    tokio::time::sleep(Duration::from_millis(40)).await;
                    cur.fetch_sub(1, Ordering::SeqCst);
                    (StatusCode::OK, Json(serde_json::json!({ "id": id })))
                }
            }
        }),
    );

    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    let srv_handle = tokio::spawn(async move {
        let _ = axum::serve(listener, app).await;
    });

    let base_url = format!("http://{}", addr);
    let gdrive =
        crate::gdrive::GoogleDriveHub::new_with_base_urls("", 200.0, &base_url, &base_url).unwrap();
    gdrive.seed_test_access_token(&acc_w1.id, "tok_w1");
    gdrive.seed_test_access_token(&acc_w2.id, "tok_w2");
    let dispatcher = crate::integrations::IntegrationDispatcher::new().unwrap();
    let coord = SyncCoordinator::new(db.clone(), gdrive, dispatcher);

    let req = FmTransferReq {
        src_medium: "gdrive".into(),
        src_drive_id: "drv_mv20".into(),
        item_ids: item_ids.clone(),
        dst_medium: "gdrive".into(),
        dst_drive_id: "drv_mv20".into(),
        dst_folder_id: "dir_dst".into(),
        dst_path: String::new(),
        delete_source: false,
    };

    db.reset_query_stats();
    let expected_stream_cap = crate::gdrive::auto_cloud_write_streams(2, 0);
    let t0 = Instant::now();
    let res = transfer_items(&coord, &req, true).await.unwrap();
    let elapsed = t0.elapsed();
    let qstats = db.query_stats();
    srv_handle.abort();

    assert_eq!(res.succeeded, 20);
    assert_eq!(res.failed, 0);
    let peak = max_in_flight.load(Ordering::SeqCst);
    assert!(peak > 1, "expected concurrent moves, peak={}", peak);
    assert!(
        peak <= expected_stream_cap,
        "peak {} exceeded auto_cloud_write_streams(2, 0) = {}",
        peak,
        expected_stream_cap
    );
    assert_eq!(
        seen_tokens.lock().len(),
        2,
        "both writable pool accounts must receive move traffic"
    );
    assert!(
        elapsed < Duration::from_millis(550),
        "20-item pooled move should finish well under 800ms serial baseline, took {:?}",
        elapsed
    );
    assert_eq!(
        qstats.get_nodes_with_paths_batch_calls, 1,
        "pre-transfer load and ownership verification must execute 1 batched read"
    );
    assert!(
        qstats.get_node_calls <= 1,
        "must not run per-item get_node queries (only dst folder lookup), got {}",
        qstats.get_node_calls
    );
    assert_eq!(
        qstats.blocking_write_calls, 1,
        "20-item same-drive move must execute 1 batched SQLite write transaction"
    );
    assert_eq!(qstats.commit_cloud_transfer_batch_calls, 1);

    for fid in &item_ids {
        let node = db.get_node(fid).await.unwrap().unwrap();
        assert_eq!(node.parent_id, "dir_dst");
    }
}

#[tokio::test]
async fn test_bulk_single_file_copy_20_items_pooled_concurrent_and_batched_db() {
    use axum::{
        extract::Path as AxumPath,
        http::{HeaderMap, StatusCode},
        routing::post,
        Json, Router,
    };
    use parking_lot::Mutex;
    use std::collections::HashSet;
    use std::sync::atomic::{AtomicUsize, Ordering};
    use std::time::{Duration, Instant};

    let tmp = tempfile::tempdir().unwrap();
    let db = Database::open(&tmp.path().join("fm_bulk_copy_20.db")).unwrap();

    let make_acc = |id: &str, read_only: bool| GoogleAccount {
        id: id.into(),
        name: id.into(),
        email: format!("{}@example.com", id),
        auth_type: GoogleAuthType::OAuth,
        client_id: "cid".into(),
        client_secret: "csec".into(),
        refresh_token: "rt".into(),
        sa_private_key: String::new(),
        sa_project_id: String::new(),
        sa_token_uri: String::new(),
        oauth_scopes: String::new(),
        qps_limit: Some(200.0),
        enabled: true,
        read_only_lock: read_only,
        created_at: chrono::Utc::now(),
    };

    let acc_primary = make_acc("acc_primary", true);
    let acc_w1 = make_acc("acc_w1", false);
    let acc_w2 = make_acc("acc_w2", false);
    db.upsert_account(&acc_primary).await.unwrap();
    db.upsert_account(&acc_w1).await.unwrap();
    db.upsert_account(&acc_w2).await.unwrap();

    let pool = AccountPool {
        id: "pool_copy_20".into(),
        name: "CopyPool20".into(),
        description: String::new(),
        account_ids: vec![acc_w1.id.clone(), acc_w2.id.clone()],
        strategy: PoolScheduleStrategy::LeastInflight,
        max_concurrency: 8,
        cooldown_base_secs: 5,
        created_at: chrono::Utc::now(),
    };
    db.upsert_pool(&pool).await.unwrap();

    let src_drive = DriveRecord {
        drive_id: "drv_src20".into(),
        drive_name: "SrcDrive20".into(),
        account_id: acc_primary.id.clone(),
        watch_account_id: String::new(),
        pool_id: String::new(),
        pull_concurrency_mode: "auto".into(),
        pull_concurrency: 0,
        pull_stream_cap: 0,
        pull_calibrated_at: None,
        remark: String::new(),
        is_team_drive: true,
        start_page_token: String::new(),
        watch_channel_id: String::new(),
        watch_resource_id: String::new(),
        watch_expiration: None,
        last_full_sync_at: None,
        last_inc_sync_at: None,
        total_nodes: 0,
    };
    let dst_drive = DriveRecord {
        drive_id: "drv_dst20".into(),
        drive_name: "DstDrive20".into(),
        account_id: acc_primary.id.clone(),
        pool_id: pool.id.clone(),
        ..src_drive.clone()
    };
    db.upsert_drive(&src_drive).await.unwrap();
    db.upsert_drive(&dst_drive).await.unwrap();

    let mut src_nodes = Vec::with_capacity(20);
    let mut item_ids = Vec::with_capacity(20);
    for i in 0..20usize {
        let fid = format!("cp20_file_{:02}", i);
        src_nodes.push(CloudNode {
            id: fid.clone(),
            drive_id: "drv_src20".into(),
            parent_id: "drv_src20".into(),
            name: format!("Movie{:02}.mkv", i),
            mime_type: "video/x-matroska".into(),
            is_dir: false,
            size: 4096,
            md5_checksum: String::new(),
            modified_time: 1,
            shortcut_target_id: String::new(),
            shortcut_target_mime: String::new(),
            trashed: false,
        });
        item_ids.push(fid);
    }
    db.replace_drive_tree(&src_drive, &src_nodes).await.unwrap();
    db.replace_drive_tree(
        &dst_drive,
        &[CloudNode {
            id: "dst_folder_20".into(),
            drive_id: "drv_dst20".into(),
            parent_id: "drv_dst20".into(),
            name: "Dest".into(),
            mime_type: "application/vnd.google-apps.folder".into(),
            is_dir: true,
            size: 0,
            md5_checksum: String::new(),
            modified_time: 1,
            shortcut_target_id: String::new(),
            shortcut_target_mime: String::new(),
            trashed: false,
        }],
    )
    .await
    .unwrap();

    let in_flight = Arc::new(AtomicUsize::new(0));
    let max_in_flight = Arc::new(AtomicUsize::new(0));
    let next_id = Arc::new(AtomicUsize::new(1));
    let seen_tokens = Arc::new(Mutex::new(HashSet::<String>::new()));

    let app = Router::new().route(
        "/drive/v3/files/:id/copy",
        post({
            let cur = in_flight.clone();
            let mx = max_in_flight.clone();
            let seq = next_id.clone();
            let tokens = seen_tokens.clone();
            move |AxumPath(_id): AxumPath<String>,
                  headers: HeaderMap,
                  Json(body): Json<serde_json::Value>| {
                let cur = cur.clone();
                let mx = mx.clone();
                let seq = seq.clone();
                let tokens = tokens.clone();
                async move {
                    let now = cur.fetch_add(1, Ordering::SeqCst) + 1;
                    mx.fetch_max(now, Ordering::SeqCst);
                    if let Some(auth) = headers
                        .get(axum::http::header::AUTHORIZATION)
                        .and_then(|v| v.to_str().ok())
                    {
                        tokens.lock().insert(auth.to_string());
                    }
                    tokio::time::sleep(Duration::from_millis(40)).await;
                    let new_id = format!("dst_cp20_{}", seq.fetch_add(1, Ordering::SeqCst));
                    cur.fetch_sub(1, Ordering::SeqCst);
                    (
                        StatusCode::OK,
                        Json(serde_json::json!({
                            "id": new_id,
                            "name": body["name"],
                            "parents": body["parents"],
                            "mimeType": "video/x-matroska",
                            "size": "4096"
                        })),
                    )
                }
            }
        }),
    );

    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    let srv_handle = tokio::spawn(async move {
        let _ = axum::serve(listener, app).await;
    });

    let base_url = format!("http://{}", addr);
    let gdrive =
        crate::gdrive::GoogleDriveHub::new_with_base_urls("", 200.0, &base_url, &base_url).unwrap();
    gdrive.seed_test_access_token(&acc_w1.id, "tok_w1");
    gdrive.seed_test_access_token(&acc_w2.id, "tok_w2");
    let dispatcher = crate::integrations::IntegrationDispatcher::new().unwrap();
    let coord = SyncCoordinator::new(db.clone(), gdrive, dispatcher);

    let req = FmTransferReq {
        src_medium: "gdrive".into(),
        src_drive_id: "drv_src20".into(),
        item_ids,
        dst_medium: "gdrive".into(),
        dst_drive_id: "drv_dst20".into(),
        dst_folder_id: "dst_folder_20".into(),
        dst_path: String::new(),
        delete_source: false,
    };

    db.reset_query_stats();
    let expected_stream_cap = crate::gdrive::auto_cloud_write_streams(2, 0);
    let t0 = Instant::now();
    let res = transfer_items(&coord, &req, false).await.unwrap();
    let elapsed = t0.elapsed();
    let qstats = db.query_stats();
    srv_handle.abort();

    assert_eq!(res.succeeded, 20);
    assert_eq!(res.failed, 0);
    let peak = max_in_flight.load(Ordering::SeqCst);
    assert!(peak > 1, "expected concurrent file copies, peak={}", peak);
    assert!(
        peak <= expected_stream_cap,
        "peak {} exceeded auto_cloud_write_streams(2, 0) = {}",
        peak,
        expected_stream_cap
    );
    assert_eq!(
        seen_tokens.lock().len(),
        2,
        "both writable pool accounts must receive copy traffic"
    );
    assert!(
        elapsed < Duration::from_millis(550),
        "20-item pooled copy should finish well under 800ms serial baseline, took {:?}",
        elapsed
    );
    assert_eq!(qstats.get_nodes_with_paths_batch_calls, 1);
    assert!(
        qstats.get_node_calls <= 1,
        "must not run per-item get_node queries, got {}",
        qstats.get_node_calls
    );
    assert_eq!(
        qstats.blocking_write_calls, 1,
        "20-file bulk copy must commit all nodes and drive count in 1 SQLite write transaction"
    );
    assert_eq!(qstats.commit_cloud_transfer_batch_calls, 1);

    let dst_children = db
        .browse_children("drv_dst20", "dst_folder_20")
        .await
        .unwrap();
    assert_eq!(dst_children.len(), 20);
    let dst_rec = db.get_drive("drv_dst20").await.unwrap().unwrap();
    assert_eq!(dst_rec.total_nodes, 21);
}

#[tokio::test]
async fn test_cross_drive_move_pooled_trash_and_partial_failure_safety() {
    use axum::{
        extract::Path as AxumPath,
        http::{HeaderMap, StatusCode},
        routing::{patch, post},
        Json, Router,
    };
    use parking_lot::Mutex;
    use std::collections::HashSet;
    use std::sync::atomic::{AtomicUsize, Ordering};
    use std::time::Duration;

    let tmp = tempfile::tempdir().unwrap();
    let db = Database::open(&tmp.path().join("fm_xdrive_move.db")).unwrap();

    let make_acc = |id: &str, read_only: bool| GoogleAccount {
        id: id.into(),
        name: id.into(),
        email: format!("{}@example.com", id),
        auth_type: GoogleAuthType::OAuth,
        client_id: "cid".into(),
        client_secret: "csec".into(),
        refresh_token: "rt".into(),
        sa_private_key: String::new(),
        sa_project_id: String::new(),
        sa_token_uri: String::new(),
        oauth_scopes: String::new(),
        qps_limit: Some(200.0),
        enabled: true,
        read_only_lock: read_only,
        created_at: chrono::Utc::now(),
    };

    let acc_ro = make_acc("acc_ro", true);
    let acc_dst1 = make_acc("acc_dst1", false);
    let acc_dst2 = make_acc("acc_dst2", false);
    let acc_src1 = make_acc("acc_src1", false);
    let acc_src2 = make_acc("acc_src2", false);
    for a in [&acc_ro, &acc_dst1, &acc_dst2, &acc_src1, &acc_src2] {
        db.upsert_account(a).await.unwrap();
    }

    let dst_pool = AccountPool {
        id: "pool_dst".into(),
        name: "DstPool".into(),
        description: String::new(),
        account_ids: vec![acc_dst1.id.clone(), acc_dst2.id.clone()],
        strategy: PoolScheduleStrategy::LeastInflight,
        max_concurrency: 8,
        cooldown_base_secs: 5,
        created_at: chrono::Utc::now(),
    };
    let src_pool = AccountPool {
        id: "pool_src".into(),
        name: "SrcPool".into(),
        description: String::new(),
        account_ids: vec![acc_src1.id.clone(), acc_src2.id.clone()],
        strategy: PoolScheduleStrategy::LeastInflight,
        max_concurrency: 8,
        cooldown_base_secs: 5,
        created_at: chrono::Utc::now(),
    };
    db.upsert_pool(&dst_pool).await.unwrap();
    db.upsert_pool(&src_pool).await.unwrap();

    let src_drive = DriveRecord {
        drive_id: "drv_src".into(),
        drive_name: "SrcDrive".into(),
        account_id: acc_ro.id.clone(),
        watch_account_id: String::new(),
        pool_id: src_pool.id.clone(),
        pull_concurrency_mode: "auto".into(),
        pull_concurrency: 0,
        pull_stream_cap: 0,
        pull_calibrated_at: None,
        remark: String::new(),
        is_team_drive: true,
        start_page_token: String::new(),
        watch_channel_id: String::new(),
        watch_resource_id: String::new(),
        watch_expiration: None,
        last_full_sync_at: None,
        last_inc_sync_at: None,
        total_nodes: 0,
    };
    let dst_drive = DriveRecord {
        drive_id: "drv_dst".into(),
        drive_name: "DstDrive".into(),
        account_id: acc_ro.id.clone(),
        pool_id: dst_pool.id.clone(),
        ..src_drive.clone()
    };
    db.upsert_drive(&src_drive).await.unwrap();
    db.upsert_drive(&dst_drive).await.unwrap();

    let mut src_nodes = Vec::new();
    let mut item_ids = Vec::new();
    for i in 0..8usize {
        let fid = format!("src_f_{}", i);
        src_nodes.push(CloudNode {
            id: fid.clone(),
            drive_id: "drv_src".into(),
            parent_id: "drv_src".into(),
            name: format!("File_{}.mkv", i),
            mime_type: "video/x-matroska".into(),
            is_dir: false,
            size: 1024,
            md5_checksum: String::new(),
            modified_time: 1,
            shortcut_target_id: String::new(),
            shortcut_target_mime: String::new(),
            trashed: false,
        });
        item_ids.push(fid);
    }
    db.replace_drive_tree(&src_drive, &src_nodes).await.unwrap();
    db.replace_drive_tree(&dst_drive, &[]).await.unwrap();

    let trash_tokens = Arc::new(Mutex::new(HashSet::<String>::new()));
    let trashed_ids = Arc::new(Mutex::new(HashSet::<String>::new()));
    let trash_in_flight = Arc::new(AtomicUsize::new(0));
    let trash_max_in_flight = Arc::new(AtomicUsize::new(0));
    let next_id = Arc::new(AtomicUsize::new(1));

    let app = Router::new()
        .route(
            "/drive/v3/files/:id/copy",
            post({
                let seq = next_id.clone();
                move |AxumPath(src_id): AxumPath<String>, Json(body): Json<serde_json::Value>| {
                    let seq = seq.clone();
                    async move {
                        tokio::time::sleep(Duration::from_millis(20)).await;
                        if src_id == "src_f_2" || src_id == "src_f_5" {
                            return (
                                StatusCode::BAD_REQUEST,
                                Json(serde_json::json!({
                                    "error": { "code": 400, "message": "simulated copy failure" }
                                })),
                            );
                        }
                        let new_id = format!("dst_f_{}", seq.fetch_add(1, Ordering::SeqCst));
                        (
                            StatusCode::OK,
                            Json(serde_json::json!({
                                "id": new_id,
                                "name": body["name"],
                                "parents": body["parents"],
                                "mimeType": "video/x-matroska",
                                "size": "1024"
                            })),
                        )
                    }
                }
            }),
        )
        .route(
            "/drive/v3/files/:id",
            patch({
                let tokens = trash_tokens.clone();
                let trashed = trashed_ids.clone();
                let cur = trash_in_flight.clone();
                let mx = trash_max_in_flight.clone();
                move |AxumPath(id): AxumPath<String>, headers: HeaderMap| {
                    let tokens = tokens.clone();
                    let trashed = trashed.clone();
                    let cur = cur.clone();
                    let mx = mx.clone();
                    async move {
                        let now = cur.fetch_add(1, Ordering::SeqCst) + 1;
                        mx.fetch_max(now, Ordering::SeqCst);
                        if let Some(auth) = headers
                            .get(axum::http::header::AUTHORIZATION)
                            .and_then(|v| v.to_str().ok())
                        {
                            tokens.lock().insert(auth.to_string());
                        }
                        tokio::time::sleep(Duration::from_millis(35)).await;
                        trashed.lock().insert(id.clone());
                        cur.fetch_sub(1, Ordering::SeqCst);
                        (StatusCode::OK, Json(serde_json::json!({ "id": id })))
                    }
                }
            }),
        );

    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    let srv_handle = tokio::spawn(async move {
        let _ = axum::serve(listener, app).await;
    });

    let base_url = format!("http://{}", addr);
    let gdrive =
        crate::gdrive::GoogleDriveHub::new_with_base_urls("", 200.0, &base_url, &base_url).unwrap();
    gdrive.seed_test_access_token(&acc_dst1.id, "tok_dst1");
    gdrive.seed_test_access_token(&acc_dst2.id, "tok_dst2");
    gdrive.seed_test_access_token(&acc_src1.id, "tok_src1");
    gdrive.seed_test_access_token(&acc_src2.id, "tok_src2");
    let dispatcher = crate::integrations::IntegrationDispatcher::new().unwrap();
    let coord = SyncCoordinator::new(db.clone(), gdrive, dispatcher);

    let req = FmTransferReq {
        src_medium: "gdrive".into(),
        src_drive_id: "drv_src".into(),
        item_ids,
        dst_medium: "gdrive".into(),
        dst_drive_id: "drv_dst".into(),
        dst_folder_id: "drv_dst".into(),
        dst_path: String::new(),
        delete_source: false,
    };

    db.reset_query_stats();
    let res = transfer_items(&coord, &req, true).await.unwrap();
    let qstats = db.query_stats();
    srv_handle.abort();

    assert_eq!(res.succeeded, 6);
    assert_eq!(res.failed, 2);
    assert_eq!(res.errors.len(), 2);
    assert_eq!(
        qstats.blocking_write_calls, 1,
        "cross-drive move must commit copies, source deletes, and drive counts in 1 transaction"
    );
    assert_eq!(qstats.commit_cloud_transfer_batch_calls, 1);

    assert!(
        trash_max_in_flight.load(Ordering::SeqCst) > 1,
        "source trashing must run concurrently"
    );
    assert_eq!(
        trash_tokens.lock().len(),
        2,
        "source trashing must distribute across both writable source pool accounts"
    );

    let trashed = trashed_ids.lock().clone();
    assert_eq!(trashed.len(), 6);
    assert!(
        !trashed.contains("src_f_2") && !trashed.contains("src_f_5"),
        "failed copies must never be trashed on source drive"
    );
    assert!(
        db.get_node("src_f_2").await.unwrap().is_some(),
        "failed copy source node must remain in SQLite"
    );
    assert!(
        db.get_node("src_f_5").await.unwrap().is_some(),
        "failed copy source node must remain in SQLite"
    );
    assert!(
        db.get_node("src_f_0").await.unwrap().is_none(),
        "trashed source node must be deleted from SQLite"
    );

    let dst_rec = db.get_drive("drv_dst").await.unwrap().unwrap();
    let src_rec = db.get_drive("drv_src").await.unwrap().unwrap();
    assert_eq!(dst_rec.total_nodes, 6);
    assert_eq!(src_rec.total_nodes, 2);
}

#[tokio::test]
async fn test_recursive_folder_copy_20_files_batches_sqlite_writes_per_level() {
    use axum::{extract::Path as AxumPath, http::StatusCode, routing::post, Json, Router};
    use std::sync::atomic::{AtomicUsize, Ordering};

    let tmp = tempfile::tempdir().unwrap();
    let db = Database::open(&tmp.path().join("fm_folder_batch_20.db")).unwrap();

    let acc_w1 = GoogleAccount {
        id: "acc_w1".into(),
        name: "W1".into(),
        email: "w1@example.com".into(),
        auth_type: GoogleAuthType::OAuth,
        client_id: "cid".into(),
        client_secret: "csec".into(),
        refresh_token: "rt".into(),
        sa_private_key: String::new(),
        sa_project_id: String::new(),
        sa_token_uri: String::new(),
        oauth_scopes: String::new(),
        qps_limit: Some(200.0),
        enabled: true,
        read_only_lock: false,
        created_at: chrono::Utc::now(),
    };
    db.upsert_account(&acc_w1).await.unwrap();

    let dst_drive = DriveRecord {
        drive_id: "drv_dst".into(),
        drive_name: "DstDrive".into(),
        account_id: acc_w1.id.clone(),
        watch_account_id: String::new(),
        pool_id: String::new(),
        pull_concurrency_mode: "auto".into(),
        pull_concurrency: 0,
        pull_stream_cap: 0,
        pull_calibrated_at: None,
        remark: String::new(),
        is_team_drive: true,
        start_page_token: String::new(),
        watch_channel_id: String::new(),
        watch_resource_id: String::new(),
        watch_expiration: None,
        last_full_sync_at: None,
        last_inc_sync_at: None,
        total_nodes: 0,
    };
    db.upsert_drive(&dst_drive).await.unwrap();

    let make_node = |id: &str, parent_id: &str, name: &str, is_dir: bool| CloudNode {
        id: id.into(),
        drive_id: "drv_src".into(),
        parent_id: parent_id.into(),
        name: name.into(),
        mime_type: if is_dir {
            "application/vnd.google-apps.folder".into()
        } else {
            "video/x-matroska".into()
        },
        is_dir,
        size: if is_dir { 0 } else { 1024 },
        md5_checksum: String::new(),
        modified_time: 1,
        shortcut_target_id: String::new(),
        shortcut_target_mime: String::new(),
        trashed: false,
    };

    let src_root = make_node("src_root", "drv_src", "ShowPack", true);
    let mut seed_nodes = vec![
        src_root.clone(),
        make_node("src_l1_a", "src_root", "Season 1", true),
        make_node("src_l1_b", "src_root", "Season 2", true),
        make_node("src_l2_a", "src_l1_a", "Extras", true),
        make_node("src_l2_b", "src_l1_b", "Extras", true),
    ];
    for i in 0..20usize {
        let parent = if i < 10 { "src_l2_a" } else { "src_l2_b" };
        seed_nodes.push(make_node(
            &format!("src_f_{:02}", i),
            parent,
            &format!("Ep{:02}.mkv", i),
            false,
        ));
    }
    db.upsert_nodes_batch(&seed_nodes).await.unwrap();

    let seq = Arc::new(AtomicUsize::new(1));
    let app = Router::new()
        .route(
            "/drive/v3/files",
            post({
                let seq = seq.clone();
                move |Json(body): Json<serde_json::Value>| {
                    let seq = seq.clone();
                    async move {
                        let id = format!("dst_dir_{}", seq.fetch_add(1, Ordering::SeqCst));
                        (
                            StatusCode::OK,
                            Json(serde_json::json!({
                                "id": id,
                                "name": body["name"],
                                "parents": body["parents"],
                                "mimeType": "application/vnd.google-apps.folder",
                                "size": "0"
                            })),
                        )
                    }
                }
            }),
        )
        .route(
            "/drive/v3/files/:id/copy",
            post({
                let seq = seq.clone();
                move |AxumPath(_src_id): AxumPath<String>, Json(body): Json<serde_json::Value>| {
                    let seq = seq.clone();
                    async move {
                        let id = format!("dst_file_{}", seq.fetch_add(1, Ordering::SeqCst));
                        (
                            StatusCode::OK,
                            Json(serde_json::json!({
                                "id": id,
                                "name": body["name"],
                                "parents": body["parents"],
                                "mimeType": "video/x-matroska",
                                "size": "1024"
                            })),
                        )
                    }
                }
            }),
        );

    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    let srv_handle = tokio::spawn(async move {
        let _ = axum::serve(listener, app).await;
    });

    let base_url = format!("http://{}", addr);
    let gdrive =
        crate::gdrive::GoogleDriveHub::new_with_base_urls("", 200.0, &base_url, &base_url).unwrap();
    gdrive.seed_test_access_token(&acc_w1.id, "tok_w1");
    let dispatcher = crate::integrations::IntegrationDispatcher::new().unwrap();
    let coord = SyncCoordinator::new(db.clone(), gdrive, dispatcher);

    db.reset_query_stats();
    let (copied, _new_root) =
        copy_cloud_folder_recursive(&coord, &dst_drive, &acc_w1, &src_root, "drv_dst")
            .await
            .unwrap();
    let qstats = db.query_stats();
    srv_handle.abort();

    assert_eq!(copied, 25, "1 root + 2 L1 + 2 L2 + 20 files = 25");
    assert_eq!(
        qstats.upsert_node_calls, 0,
        "recursive folder copy must not issue per-node upsert_node calls"
    );
    assert_eq!(
        qstats.upsert_nodes_batch_calls, 4,
        "expected 1 batch write per folder level (3 levels) plus 1 for files"
    );
    assert_eq!(qstats.blocking_write_calls, 4);
}

#[tokio::test]
async fn test_cloud_transfer_upfront_auth_and_missing_node_behavior() {
    let tmp = tempfile::tempdir().unwrap();
    let db = Database::open(&tmp.path().join("fm_auth_missing.db")).unwrap();

    let acc_rw = GoogleAccount {
        id: "acc_rw".into(),
        name: "RW".into(),
        email: "rw@example.com".into(),
        auth_type: GoogleAuthType::OAuth,
        client_id: "cid".into(),
        client_secret: "csec".into(),
        refresh_token: "rt".into(),
        sa_private_key: String::new(),
        sa_project_id: String::new(),
        sa_token_uri: String::new(),
        oauth_scopes: String::new(),
        qps_limit: Some(200.0),
        enabled: true,
        read_only_lock: false,
        created_at: chrono::Utc::now(),
    };
    let acc_ro = GoogleAccount {
        id: "acc_ro".into(),
        name: "RO".into(),
        email: "ro@example.com".into(),
        read_only_lock: true,
        ..acc_rw.clone()
    };
    db.upsert_account(&acc_rw).await.unwrap();
    db.upsert_account(&acc_ro).await.unwrap();

    let drv_rw = DriveRecord {
        drive_id: "drv_rw".into(),
        drive_name: "RwDrive".into(),
        account_id: acc_rw.id.clone(),
        watch_account_id: String::new(),
        pool_id: String::new(),
        pull_concurrency_mode: "auto".into(),
        pull_concurrency: 0,
        pull_stream_cap: 0,
        pull_calibrated_at: None,
        remark: String::new(),
        is_team_drive: true,
        start_page_token: "1".into(),
        watch_channel_id: String::new(),
        watch_resource_id: String::new(),
        watch_expiration: None,
        last_full_sync_at: None,
        last_inc_sync_at: None,
        total_nodes: 0,
    };
    let drv_ro = DriveRecord {
        drive_id: "drv_ro".into(),
        drive_name: "RoDrive".into(),
        account_id: acc_ro.id.clone(),
        ..drv_rw.clone()
    };
    db.upsert_drive(&drv_rw).await.unwrap();
    db.upsert_drive(&drv_ro).await.unwrap();

    let ro_node = CloudNode {
        id: "node_in_ro".into(),
        drive_id: "drv_ro".into(),
        parent_id: "drv_ro".into(),
        name: "secret.mkv".into(),
        mime_type: "video/x-matroska".into(),
        is_dir: false,
        size: 100,
        md5_checksum: String::new(),
        modified_time: 1,
        shortcut_target_id: String::new(),
        shortcut_target_mime: String::new(),
        trashed: false,
    };
    db.replace_drive_tree(&drv_ro, &[ro_node]).await.unwrap();
    db.replace_drive_tree(&drv_rw, &[]).await.unwrap();

    let gdrive = crate::gdrive::GoogleDriveHub::new("", 4.0).unwrap();
    let dispatcher = crate::integrations::IntegrationDispatcher::new().unwrap();
    let coord = SyncCoordinator::new(db.clone(), gdrive, dispatcher);

    // Spoofed item belonging to drv_ro when src_drive_id is drv_rw must fail upfront.
    let err = transfer_items(
        &coord,
        &FmTransferReq {
            src_medium: "gdrive".into(),
            src_drive_id: "drv_rw".into(),
            item_ids: vec!["node_in_ro".into()],
            dst_medium: "gdrive".into(),
            dst_drive_id: "drv_rw".into(),
            dst_folder_id: "drv_rw".into(),
            dst_path: String::new(),
            delete_source: false,
        },
        false,
    )
    .await
    .unwrap_err();
    assert!(
        is_access_denied_error(&err.to_string()),
        "cross-drive ownership mismatch must fail with ACCESS_DENIED_PREFIX: {}",
        err
    );

    // Missing node when src_drive_id is non-empty must fail upfront with ACCESS_DENIED_PREFIX.
    let err = transfer_items(
        &coord,
        &FmTransferReq {
            src_medium: "gdrive".into(),
            src_drive_id: "drv_rw".into(),
            item_ids: vec!["nonexistent_id".into()],
            dst_medium: "gdrive".into(),
            dst_drive_id: "drv_rw".into(),
            dst_folder_id: "drv_rw".into(),
            dst_path: String::new(),
            delete_source: false,
        },
        false,
    )
    .await
    .unwrap_err();
    assert!(
        is_access_denied_error(&err.to_string()),
        "missing node with non-empty src_drive_id must fail upfront: {}",
        err
    );

    // Non-mutating copy with empty src_drive_id records missing nodes in out.failed and out.errors.
    let res = transfer_items(
        &coord,
        &FmTransferReq {
            src_medium: "gdrive".into(),
            src_drive_id: String::new(),
            item_ids: vec!["missing_a".into(), "missing_b".into()],
            dst_medium: "gdrive".into(),
            dst_drive_id: "drv_rw".into(),
            dst_folder_id: "drv_rw".into(),
            dst_path: String::new(),
            delete_source: false,
        },
        false,
    )
    .await
    .unwrap();
    assert_eq!(res.succeeded, 0);
    assert_eq!(res.failed, 2);
    assert_eq!(
        res.errors,
        vec![
            "未找到云端节点 missing_a".to_string(),
            "未找到云端节点 missing_b".to_string()
        ]
    );
}

#[tokio::test]
async fn test_cross_drive_folder_copy_and_move_exceed_32_levels_and_300_files() {
    use axum::{
        extract::Path as AxumPath,
        http::StatusCode,
        routing::{patch, post},
        Json, Router,
    };
    use parking_lot::Mutex;
    use std::collections::HashSet;
    use std::sync::atomic::{AtomicUsize, Ordering};

    let tmp = tempfile::tempdir().unwrap();
    let db = Database::open(&tmp.path().join("fm_deep_large_folder.db")).unwrap();

    let acc = GoogleAccount {
        id: "acc_fast".into(),
        name: "Fast".into(),
        email: "fast@example.com".into(),
        auth_type: GoogleAuthType::OAuth,
        client_id: "cid".into(),
        client_secret: "csec".into(),
        refresh_token: "rt".into(),
        sa_private_key: String::new(),
        sa_project_id: String::new(),
        sa_token_uri: String::new(),
        oauth_scopes: String::new(),
        qps_limit: Some(5000.0),
        enabled: true,
        read_only_lock: false,
        created_at: chrono::Utc::now(),
    };
    db.upsert_account(&acc).await.unwrap();

    let src_drive = DriveRecord {
        drive_id: "drv_src_big".into(),
        drive_name: "SrcBig".into(),
        account_id: acc.id.clone(),
        watch_account_id: String::new(),
        pool_id: String::new(),
        pull_concurrency_mode: "auto".into(),
        pull_concurrency: 0,
        pull_stream_cap: 0,
        pull_calibrated_at: None,
        remark: String::new(),
        is_team_drive: true,
        start_page_token: String::new(),
        watch_channel_id: String::new(),
        watch_resource_id: String::new(),
        watch_expiration: None,
        last_full_sync_at: None,
        last_inc_sync_at: None,
        total_nodes: 0,
    };
    let dst_drive = DriveRecord {
        drive_id: "drv_dst_big".into(),
        drive_name: "DstBig".into(),
        ..src_drive.clone()
    };
    db.upsert_drive(&src_drive).await.unwrap();
    db.upsert_drive(&dst_drive).await.unwrap();

    let make_node = |id: &str, parent_id: &str, name: &str, is_dir: bool| CloudNode {
        id: id.into(),
        drive_id: "drv_src_big".into(),
        parent_id: parent_id.into(),
        name: name.into(),
        mime_type: if is_dir {
            "application/vnd.google-apps.folder".into()
        } else {
            "video/x-matroska".into()
        },
        is_dir,
        size: if is_dir { 0 } else { 128 },
        md5_checksum: String::new(),
        modified_time: 1,
        shortcut_target_id: String::new(),
        shortcut_target_mime: String::new(),
        trashed: false,
    };

    let depth = 36usize;
    let total_files = 320usize;
    let mut src_nodes = vec![make_node("src_root", "drv_src_big", "DeepPack", true)];
    let mut parent = "src_root".to_string();
    for lvl in 1..=depth {
        let dir_id = format!("src_lvl_{:02}", lvl);
        src_nodes.push(make_node(&dir_id, &parent, &format!("L{:02}", lvl), true));
        parent = dir_id;
    }
    for i in 0..total_files {
        let target_parent = if i < 10 {
            format!("src_lvl_{:02}", depth)
        } else {
            format!("src_lvl_{:02}", (i % depth) + 1)
        };
        src_nodes.push(make_node(
            &format!("src_file_{:03}", i),
            &target_parent,
            &format!("Ep{:03}.mkv", i),
            false,
        ));
    }
    db.replace_drive_tree(&src_drive, &src_nodes).await.unwrap();
    db.replace_drive_tree(&dst_drive, &[]).await.unwrap();

    let created_dirs = Arc::new(AtomicUsize::new(0));
    let copied_files = Arc::new(AtomicUsize::new(0));
    let trashed_ids = Arc::new(Mutex::new(HashSet::<String>::new()));

    let app = Router::new()
        .route(
            "/drive/v3/files",
            post({
                let dirs = created_dirs.clone();
                move |Json(body): Json<serde_json::Value>| {
                    let dirs = dirs.clone();
                    async move {
                        let seq = dirs.fetch_add(1, Ordering::SeqCst) + 1;
                        let id = format!("dst_dir_{}", seq);
                        (
                            StatusCode::OK,
                            Json(serde_json::json!({
                                "id": id,
                                "name": body["name"],
                                "parents": body["parents"],
                                "mimeType": "application/vnd.google-apps.folder",
                                "size": "0"
                            })),
                        )
                    }
                }
            }),
        )
        .route(
            "/drive/v3/files/:id/copy",
            post({
                let files = copied_files.clone();
                move |AxumPath(_src_id): AxumPath<String>, Json(body): Json<serde_json::Value>| {
                    let files = files.clone();
                    async move {
                        let seq = files.fetch_add(1, Ordering::SeqCst) + 1;
                        let id = format!("dst_file_{}", seq);
                        (
                            StatusCode::OK,
                            Json(serde_json::json!({
                                "id": id,
                                "name": body["name"],
                                "parents": body["parents"],
                                "mimeType": "video/x-matroska",
                                "size": "128"
                            })),
                        )
                    }
                }
            }),
        )
        .route(
            "/drive/v3/files/:id",
            patch({
                let trashed = trashed_ids.clone();
                move |AxumPath(id): AxumPath<String>| {
                    let trashed = trashed.clone();
                    async move {
                        trashed.lock().insert(id.clone());
                        (StatusCode::OK, Json(serde_json::json!({ "id": id })))
                    }
                }
            }),
        );

    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    let srv_handle = tokio::spawn(async move {
        let _ = axum::serve(listener, app).await;
    });

    let base_url = format!("http://{}", addr);
    let gdrive =
        crate::gdrive::GoogleDriveHub::new_with_base_urls("", 5000.0, &base_url, &base_url)
            .unwrap();
    gdrive.seed_test_access_token(&acc.id, "tok_fast");
    let dispatcher = crate::integrations::IntegrationDispatcher::new().unwrap();
    let coord = SyncCoordinator::new(db.clone(), gdrive, dispatcher);

    let req = FmTransferReq {
        src_medium: "gdrive".into(),
        src_drive_id: "drv_src_big".into(),
        item_ids: vec!["src_root".into()],
        dst_medium: "gdrive".into(),
        dst_drive_id: "drv_dst_big".into(),
        dst_folder_id: "drv_dst_big".into(),
        dst_path: String::new(),
        delete_source: false,
    };

    let copy_res = transfer_items(&coord, &req, false).await.unwrap();
    assert_eq!(copy_res.succeeded, 1);
    assert_eq!(copy_res.failed, 0);
    assert!(copy_res.errors.is_empty());
    assert_eq!(created_dirs.load(Ordering::SeqCst), 1 + depth);
    assert_eq!(copied_files.load(Ordering::SeqCst), total_files);
    assert!(trashed_ids.lock().is_empty());
    assert!(db.get_node("src_root").await.unwrap().is_some());

    let move_res = transfer_items(&coord, &req, true).await.unwrap();
    srv_handle.abort();

    assert_eq!(move_res.succeeded, 1);
    assert_eq!(move_res.failed, 0);
    assert!(move_res.errors.is_empty());
    assert_eq!(created_dirs.load(Ordering::SeqCst), 2 * (1 + depth));
    assert_eq!(copied_files.load(Ordering::SeqCst), 2 * total_files);
    assert!(trashed_ids.lock().contains("src_root"));
    assert!(db.get_node("src_root").await.unwrap().is_none());
    let dst_rec = db.get_drive("drv_dst_big").await.unwrap().unwrap();
    assert_eq!(dst_rec.total_nodes as usize, 2 * (1 + depth + total_files));
}

#[tokio::test]
async fn test_stalled_folder_hierarchy_and_unmapped_parent_fail_without_trashing_source() {
    use super::cloud_copy::{build_folder_file_jobs, create_cloud_folder_levels, FolderCopyPool};
    use axum::{
        extract::Path as AxumPath,
        http::StatusCode,
        routing::{patch, post},
        Json, Router,
    };
    use parking_lot::Mutex;
    use std::collections::{HashMap, HashSet};
    use std::sync::atomic::{AtomicUsize, Ordering};

    let tmp = tempfile::tempdir().unwrap();
    let db = Database::open(&tmp.path().join("fm_stall_unmapped.db")).unwrap();

    let acc = GoogleAccount {
        id: "acc_u".into(),
        name: "U".into(),
        email: "u@example.com".into(),
        auth_type: GoogleAuthType::OAuth,
        client_id: "cid".into(),
        client_secret: "csec".into(),
        refresh_token: "rt".into(),
        sa_private_key: String::new(),
        sa_project_id: String::new(),
        sa_token_uri: String::new(),
        oauth_scopes: String::new(),
        qps_limit: Some(500.0),
        enabled: true,
        read_only_lock: false,
        created_at: chrono::Utc::now(),
    };
    db.upsert_account(&acc).await.unwrap();

    let src_drive = DriveRecord {
        drive_id: "drv_src_u".into(),
        drive_name: "SrcU".into(),
        account_id: acc.id.clone(),
        watch_account_id: String::new(),
        pool_id: String::new(),
        pull_concurrency_mode: "auto".into(),
        pull_concurrency: 0,
        pull_stream_cap: 0,
        pull_calibrated_at: None,
        remark: String::new(),
        is_team_drive: true,
        start_page_token: String::new(),
        watch_channel_id: String::new(),
        watch_resource_id: String::new(),
        watch_expiration: None,
        last_full_sync_at: None,
        last_inc_sync_at: None,
        total_nodes: 0,
    };
    let dst_drive = DriveRecord {
        drive_id: "drv_dst_u".into(),
        drive_name: "DstU".into(),
        ..src_drive.clone()
    };
    db.upsert_drive(&src_drive).await.unwrap();
    db.upsert_drive(&dst_drive).await.unwrap();

    let make_node = |id: &str, parent_id: &str, name: &str, is_dir: bool| CloudNode {
        id: id.into(),
        drive_id: "drv_src_u".into(),
        parent_id: parent_id.into(),
        name: name.into(),
        mime_type: if is_dir {
            "application/vnd.google-apps.folder".into()
        } else {
            "video/x-matroska".into()
        },
        is_dir,
        size: if is_dir { 0 } else { 100 },
        md5_checksum: String::new(),
        modified_time: 1,
        shortcut_target_id: String::new(),
        shortcut_target_mime: String::new(),
        trashed: false,
    };

    let dir_calls = Arc::new(AtomicUsize::new(0));
    let trashed_ids = Arc::new(Mutex::new(HashSet::<String>::new()));

    let app = Router::new()
        .route(
            "/drive/v3/files",
            post({
                let dir_calls = dir_calls.clone();
                move |Json(body): Json<serde_json::Value>| {
                    let dir_calls = dir_calls.clone();
                    async move {
                        let n = dir_calls.fetch_add(1, Ordering::SeqCst) + 1;
                        if n >= 2 {
                            return (
                                StatusCode::BAD_REQUEST,
                                Json(serde_json::json!({
                                    "error": { "code": 400, "message": "simulated subfolder error" }
                                })),
                            );
                        }
                        (
                            StatusCode::OK,
                            Json(serde_json::json!({
                                "id": format!("dst_root_{}", n),
                                "name": body["name"],
                                "parents": body["parents"],
                                "mimeType": "application/vnd.google-apps.folder",
                                "size": "0"
                            })),
                        )
                    }
                }
            }),
        )
        .route(
            "/drive/v3/files/:id",
            patch({
                let trashed = trashed_ids.clone();
                move |AxumPath(id): AxumPath<String>| {
                    let trashed = trashed.clone();
                    async move {
                        trashed.lock().insert(id.clone());
                        (StatusCode::OK, Json(serde_json::json!({ "id": id })))
                    }
                }
            }),
        );

    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    let srv_handle = tokio::spawn(async move {
        let _ = axum::serve(listener, app).await;
    });

    let base_url = format!("http://{}", addr);
    let gdrive =
        crate::gdrive::GoogleDriveHub::new_with_base_urls("", 500.0, &base_url, &base_url).unwrap();
    gdrive.seed_test_access_token(&acc.id, "tok_u");
    let dispatcher = crate::integrations::IntegrationDispatcher::new().unwrap();
    let coord = SyncCoordinator::new(db.clone(), gdrive, dispatcher);

    // Direct check: stalled folder hierarchy with missing parent mapping must error.
    let mut id_map = HashMap::new();
    id_map.insert("src_root".to_string(), "dst_root_1".to_string());
    let mut mutated_count = 1usize;
    let pool = FolderCopyPool {
        dst_drive_id: "drv_dst_u",
        write_accts: std::slice::from_ref(&acc),
        pool_key: "write:direct",
        strategy: PoolScheduleStrategy::Failover,
        cooldown_secs: 5,
        persist_to_db: false,
    };
    let stall_err = create_cloud_folder_levels(
        &coord,
        &pool,
        vec![make_node("orphan_dir", "missing_parent", "Orphan", true)],
        2,
        &mut id_map,
        &mut mutated_count,
    )
    .await
    .unwrap_err();
    assert!(
        stall_err.to_string().contains("停滞"),
        "expected stall error, got: {}",
        stall_err
    );

    // Direct check: file with unmapped parent_id must fail before any file copy runs.
    let unmapped_err = build_folder_file_jobs(
        vec![make_node(
            "orphan_file",
            "missing_parent",
            "Orphan.mkv",
            false,
        )],
        &id_map,
    )
    .unwrap_err();
    assert!(
        unmapped_err.to_string().contains("missing_parent"),
        "expected unmapped parent error, got: {}",
        unmapped_err
    );

    // End-to-end cross-drive move when subfolder creation fails must leave source untrashed.
    let src_nodes = vec![
        make_node("src_root", "drv_src_u", "Pack", true),
        make_node("src_sub", "src_root", "Sub", true),
        make_node("src_file", "src_sub", "Ep01.mkv", false),
    ];
    db.replace_drive_tree(&src_drive, &src_nodes).await.unwrap();
    db.replace_drive_tree(&dst_drive, &[]).await.unwrap();

    let req = FmTransferReq {
        src_medium: "gdrive".into(),
        src_drive_id: "drv_src_u".into(),
        item_ids: vec!["src_root".into()],
        dst_medium: "gdrive".into(),
        dst_drive_id: "drv_dst_u".into(),
        dst_folder_id: "drv_dst_u".into(),
        dst_path: String::new(),
        delete_source: false,
    };
    let res = transfer_items(&coord, &req, true).await.unwrap();
    srv_handle.abort();

    assert_eq!(res.succeeded, 0);
    assert_eq!(res.failed, 1);
    assert_eq!(res.errors.len(), 1);
    assert!(
        !trashed_ids.lock().contains("src_root"),
        "source folder must remain untrashed when folder copy fails"
    );
    assert!(
        trashed_ids.lock().contains("dst_root_1"),
        "partial destination root must be rolled back"
    );
    assert!(db.get_node("src_root").await.unwrap().is_some());
    assert!(db.get_node("dst_root_1").await.unwrap().is_none());
}

#[tokio::test]
async fn test_mid_copy_failure_rolls_back_and_reconciles_tokenized_drive() {
    use axum::{
        extract::Path as AxumPath,
        http::StatusCode,
        routing::{get, patch, post},
        Json, Router,
    };
    use parking_lot::Mutex;
    use std::collections::HashSet;
    use std::sync::atomic::{AtomicUsize, Ordering};

    let tmp = tempfile::tempdir().unwrap();
    let db = Database::open(&tmp.path().join("fm_rollback_reconcile.db")).unwrap();

    let acc = GoogleAccount {
        id: "acc_tok".into(),
        name: "Tok".into(),
        email: "tok@example.com".into(),
        auth_type: GoogleAuthType::OAuth,
        client_id: "cid".into(),
        client_secret: "csec".into(),
        refresh_token: "rt".into(),
        sa_private_key: String::new(),
        sa_project_id: String::new(),
        sa_token_uri: String::new(),
        oauth_scopes: String::new(),
        qps_limit: Some(500.0),
        enabled: true,
        read_only_lock: false,
        created_at: chrono::Utc::now(),
    };
    db.upsert_account(&acc).await.unwrap();

    let src_drive = DriveRecord {
        drive_id: "drv_src_tok".into(),
        drive_name: "SrcTok".into(),
        account_id: acc.id.clone(),
        watch_account_id: String::new(),
        pool_id: String::new(),
        pull_concurrency_mode: "auto".into(),
        pull_concurrency: 0,
        pull_stream_cap: 0,
        pull_calibrated_at: None,
        remark: String::new(),
        is_team_drive: true,
        start_page_token: String::new(),
        watch_channel_id: String::new(),
        watch_resource_id: String::new(),
        watch_expiration: None,
        last_full_sync_at: None,
        last_inc_sync_at: None,
        total_nodes: 0,
    };
    let dst_drive = DriveRecord {
        drive_id: "drv_dst_tok".into(),
        drive_name: "DstTok".into(),
        start_page_token: "tok_100".into(),
        ..src_drive.clone()
    };
    db.upsert_drive(&src_drive).await.unwrap();
    db.upsert_drive(&dst_drive).await.unwrap();

    let make_node = |id: &str, parent_id: &str, name: &str, is_dir: bool| CloudNode {
        id: id.into(),
        drive_id: "drv_src_tok".into(),
        parent_id: parent_id.into(),
        name: name.into(),
        mime_type: if is_dir {
            "application/vnd.google-apps.folder".into()
        } else {
            "video/x-matroska".into()
        },
        is_dir,
        size: if is_dir { 0 } else { 512 },
        md5_checksum: String::new(),
        modified_time: 1,
        shortcut_target_id: String::new(),
        shortcut_target_mime: String::new(),
        trashed: false,
    };
    let src_nodes = vec![
        make_node("src_root", "drv_src_tok", "Season1", true),
        make_node("src_f_ok", "src_root", "Ep01.mkv", false),
        make_node("src_f_fail", "src_root", "Ep02.mkv", false),
    ];
    db.replace_drive_tree(&src_drive, &src_nodes).await.unwrap();
    db.replace_drive_tree(&dst_drive, &[]).await.unwrap();

    let seq = Arc::new(AtomicUsize::new(0));
    let trashed_ids = Arc::new(Mutex::new(HashSet::<String>::new()));
    let changes_calls = Arc::new(AtomicUsize::new(0));

    let app = Router::new()
        .route(
            "/drive/v3/files",
            post({
                let seq = seq.clone();
                move |Json(body): Json<serde_json::Value>| {
                    let seq = seq.clone();
                    async move {
                        let id = format!("dst_root_{}", seq.fetch_add(1, Ordering::SeqCst) + 1);
                        (
                            StatusCode::OK,
                            Json(serde_json::json!({
                                "id": id,
                                "name": body["name"],
                                "parents": body["parents"],
                                "mimeType": "application/vnd.google-apps.folder",
                                "size": "0"
                            })),
                        )
                    }
                }
            }),
        )
        .route(
            "/drive/v3/files/:id/copy",
            post({
                let seq = seq.clone();
                move |AxumPath(src_id): AxumPath<String>, Json(body): Json<serde_json::Value>| {
                    let seq = seq.clone();
                    async move {
                        if src_id == "src_f_fail" {
                            return (
                                StatusCode::BAD_REQUEST,
                                Json(serde_json::json!({
                                    "error": { "code": 400, "message": "simulated mid-copy failure" }
                                })),
                            );
                        }
                        let id = format!("dst_file_{}", seq.fetch_add(1, Ordering::SeqCst) + 1);
                        (
                            StatusCode::OK,
                            Json(serde_json::json!({
                                "id": id,
                                "name": body["name"],
                                "parents": body["parents"],
                                "mimeType": "video/x-matroska",
                                "size": "512"
                            })),
                        )
                    }
                }
            }),
        )
        .route(
            "/drive/v3/files/:id",
            patch({
                let trashed = trashed_ids.clone();
                move |AxumPath(id): AxumPath<String>| {
                    let trashed = trashed.clone();
                    async move {
                        trashed.lock().insert(id.clone());
                        (StatusCode::OK, Json(serde_json::json!({ "id": id })))
                    }
                }
            }),
        )
        .route(
            "/drive/v3/changes",
            get({
                let changes_calls = changes_calls.clone();
                move || {
                    let changes_calls = changes_calls.clone();
                    async move {
                        changes_calls.fetch_add(1, Ordering::SeqCst);
                        (
                            StatusCode::OK,
                            Json(serde_json::json!({
                                "changes": [],
                                "newStartPageToken": "tok_101"
                            })),
                        )
                    }
                }
            }),
        );

    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    let srv_handle = tokio::spawn(async move {
        let _ = axum::serve(listener, app).await;
    });

    let base_url = format!("http://{}", addr);
    let gdrive =
        crate::gdrive::GoogleDriveHub::new_with_base_urls("", 500.0, &base_url, &base_url).unwrap();
    gdrive.seed_test_access_token(&acc.id, "tok_t");
    let dispatcher = crate::integrations::IntegrationDispatcher::new().unwrap();
    let coord = SyncCoordinator::new(db.clone(), gdrive, dispatcher);

    let req = FmTransferReq {
        src_medium: "gdrive".into(),
        src_drive_id: "drv_src_tok".into(),
        item_ids: vec!["src_root".into()],
        dst_medium: "gdrive".into(),
        dst_drive_id: "drv_dst_tok".into(),
        dst_folder_id: "drv_dst_tok".into(),
        dst_path: String::new(),
        delete_source: false,
    };

    let res = transfer_items(&coord, &req, true).await.unwrap();
    srv_handle.abort();

    assert_eq!(res.succeeded, 0);
    assert_eq!(res.failed, 1);
    assert_eq!(res.errors.len(), 1);
    assert!(
        !trashed_ids.lock().contains("src_root"),
        "source folder must remain untrashed after mid-copy failure"
    );
    assert!(
        trashed_ids.lock().contains("dst_root_1"),
        "destination rollback must trash created new_root folder"
    );
    assert!(
        changes_calls.load(Ordering::SeqCst) >= 1,
        "reconcile_drive_after_cloud_mutation must run on tokenized drive after partial writes"
    );
    let updated_dst = db.get_drive("drv_dst_tok").await.unwrap().unwrap();
    assert_eq!(updated_dst.start_page_token, "tok_101");
    assert!(db.get_node("src_root").await.unwrap().is_some());
}

#[tokio::test]
async fn test_source_trash_failure_records_failure_without_incrementing_succeeded() {
    use axum::{
        extract::Path as AxumPath,
        http::StatusCode,
        routing::{patch, post},
        Json, Router,
    };
    use std::sync::atomic::{AtomicUsize, Ordering};

    let tmp = tempfile::tempdir().unwrap();
    let db = Database::open(&tmp.path().join("fm_trash_fail_acct.db")).unwrap();

    let acc = GoogleAccount {
        id: "acc_tf".into(),
        name: "TF".into(),
        email: "tf@example.com".into(),
        auth_type: GoogleAuthType::OAuth,
        client_id: "cid".into(),
        client_secret: "csec".into(),
        refresh_token: "rt".into(),
        sa_private_key: String::new(),
        sa_project_id: String::new(),
        sa_token_uri: String::new(),
        oauth_scopes: String::new(),
        qps_limit: Some(500.0),
        enabled: true,
        read_only_lock: false,
        created_at: chrono::Utc::now(),
    };
    db.upsert_account(&acc).await.unwrap();

    let src_drive = DriveRecord {
        drive_id: "drv_src_tf".into(),
        drive_name: "SrcTF".into(),
        account_id: acc.id.clone(),
        watch_account_id: String::new(),
        pool_id: String::new(),
        pull_concurrency_mode: "auto".into(),
        pull_concurrency: 0,
        pull_stream_cap: 0,
        pull_calibrated_at: None,
        remark: String::new(),
        is_team_drive: true,
        start_page_token: String::new(),
        watch_channel_id: String::new(),
        watch_resource_id: String::new(),
        watch_expiration: None,
        last_full_sync_at: None,
        last_inc_sync_at: None,
        total_nodes: 0,
    };
    let dst_drive = DriveRecord {
        drive_id: "drv_dst_tf".into(),
        drive_name: "DstTF".into(),
        ..src_drive.clone()
    };
    db.upsert_drive(&src_drive).await.unwrap();
    db.upsert_drive(&dst_drive).await.unwrap();

    let make_node = |id: &str, parent_id: &str, name: &str, is_dir: bool| CloudNode {
        id: id.into(),
        drive_id: "drv_src_tf".into(),
        parent_id: parent_id.into(),
        name: name.into(),
        mime_type: if is_dir {
            "application/vnd.google-apps.folder".into()
        } else {
            "video/x-matroska".into()
        },
        is_dir,
        size: if is_dir { 0 } else { 256 },
        md5_checksum: String::new(),
        modified_time: 1,
        shortcut_target_id: String::new(),
        shortcut_target_mime: String::new(),
        trashed: false,
    };
    let src_nodes = vec![
        make_node("src_folder", "drv_src_tf", "Show", true),
        make_node("src_inner_file", "src_folder", "Ep01.mkv", false),
        make_node("src_top_file", "drv_src_tf", "Movie.mkv", false),
    ];
    db.replace_drive_tree(&src_drive, &src_nodes).await.unwrap();
    db.replace_drive_tree(&dst_drive, &[]).await.unwrap();

    let seq = Arc::new(AtomicUsize::new(0));
    let app = Router::new()
        .route(
            "/drive/v3/files",
            post({
                let seq = seq.clone();
                move |Json(body): Json<serde_json::Value>| {
                    let seq = seq.clone();
                    async move {
                        let id = format!("dst_dir_{}", seq.fetch_add(1, Ordering::SeqCst) + 1);
                        (
                            StatusCode::OK,
                            Json(serde_json::json!({
                                "id": id,
                                "name": body["name"],
                                "parents": body["parents"],
                                "mimeType": "application/vnd.google-apps.folder",
                                "size": "0"
                            })),
                        )
                    }
                }
            }),
        )
        .route(
            "/drive/v3/files/:id/copy",
            post({
                let seq = seq.clone();
                move |AxumPath(_src_id): AxumPath<String>, Json(body): Json<serde_json::Value>| {
                    let seq = seq.clone();
                    async move {
                        let id = format!("dst_file_{}", seq.fetch_add(1, Ordering::SeqCst) + 1);
                        (
                            StatusCode::OK,
                            Json(serde_json::json!({
                                "id": id,
                                "name": body["name"],
                                "parents": body["parents"],
                                "mimeType": "video/x-matroska",
                                "size": "256"
                            })),
                        )
                    }
                }
            }),
        )
        .route(
            "/drive/v3/files/:id",
            patch(|| async {
                (
                    StatusCode::BAD_REQUEST,
                    Json(serde_json::json!({
                        "error": { "code": 400, "message": "simulated source trash rejection" }
                    })),
                )
            }),
        );

    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    let srv_handle = tokio::spawn(async move {
        let _ = axum::serve(listener, app).await;
    });

    let base_url = format!("http://{}", addr);
    let gdrive =
        crate::gdrive::GoogleDriveHub::new_with_base_urls("", 500.0, &base_url, &base_url).unwrap();
    gdrive.seed_test_access_token(&acc.id, "tok_tf");
    let dispatcher = crate::integrations::IntegrationDispatcher::new().unwrap();
    let coord = SyncCoordinator::new(db.clone(), gdrive, dispatcher);

    let req = FmTransferReq {
        src_medium: "gdrive".into(),
        src_drive_id: "drv_src_tf".into(),
        item_ids: vec!["src_folder".into(), "src_top_file".into()],
        dst_medium: "gdrive".into(),
        dst_drive_id: "drv_dst_tf".into(),
        dst_folder_id: "drv_dst_tf".into(),
        dst_path: String::new(),
        delete_source: false,
    };

    let res = transfer_items(&coord, &req, true).await.unwrap();
    srv_handle.abort();

    assert_eq!(
        res.succeeded, 0,
        "move must not count as succeeded when source trash fails"
    );
    assert_eq!(res.failed, 2);
    assert_eq!(res.errors.len(), 2);
    assert!(
        res.errors
            .iter()
            .all(|e| e.contains("回收源项目失败") && e.contains("simulated source trash rejection")),
        "expected explicit source trash failure messages, got: {:?}",
        res.errors
    );
    assert!(db.get_node("src_folder").await.unwrap().is_some());
    assert!(db.get_node("src_top_file").await.unwrap().is_some());
    let dst_rec = db.get_drive("drv_dst_tf").await.unwrap().unwrap();
    assert_eq!(
        dst_rec.total_nodes, 3,
        "copied destination folder, inner file, and top file must be preserved"
    );
}

#[derive(Clone, Copy)]
enum WriteFaultKind {
    Forbidden403,
    RateLimit429,
    AuthDead401,
}

fn fault_http_response(
    kind: WriteFaultKind,
) -> (axum::http::StatusCode, axum::Json<serde_json::Value>) {
    match kind {
        WriteFaultKind::Forbidden403 => (
            axum::http::StatusCode::FORBIDDEN,
            axum::Json(serde_json::json!({
                "error": { "code": 403, "message": "insufficientFilePermissions" }
            })),
        ),
        WriteFaultKind::RateLimit429 => (
            axum::http::StatusCode::TOO_MANY_REQUESTS,
            axum::Json(serde_json::json!({
                "error": { "code": 429, "message": "rateLimitExceeded" }
            })),
        ),
        WriteFaultKind::AuthDead401 => (
            axum::http::StatusCode::UNAUTHORIZED,
            axum::Json(serde_json::json!({
                "error": { "code": 401, "message": "Invalid Credentials" }
            })),
        ),
    }
}

fn make_fault_test_account(id: &str, read_only: bool) -> GoogleAccount {
    GoogleAccount {
        id: id.into(),
        name: id.into(),
        email: format!("{}@example.com", id),
        auth_type: GoogleAuthType::OAuth,
        client_id: "cid".into(),
        client_secret: "csec".into(),
        refresh_token: "rt".into(),
        sa_private_key: String::new(),
        sa_project_id: String::new(),
        sa_token_uri: String::new(),
        oauth_scopes: String::new(),
        qps_limit: Some(500.0),
        enabled: true,
        read_only_lock: read_only,
        created_at: chrono::Utc::now(),
    }
}

async fn setup_failover_pool_coord(
    db: &Database,
    drive_id: &str,
    base_url: &str,
) -> (SyncCoordinator, GoogleAccount, GoogleAccount) {
    let acc_primary = make_fault_test_account("acc_primary", true);
    let acc_w1 = make_fault_test_account("acc_w1", false);
    let acc_w2 = make_fault_test_account("acc_w2", false);
    db.upsert_account(&acc_primary).await.unwrap();
    db.upsert_account(&acc_w1).await.unwrap();
    db.upsert_account(&acc_w2).await.unwrap();

    let pool = AccountPool {
        id: format!("pool_{}", drive_id),
        name: "FailoverPool".into(),
        description: String::new(),
        account_ids: vec![acc_w1.id.clone(), acc_w2.id.clone()],
        strategy: PoolScheduleStrategy::Failover,
        max_concurrency: 4,
        cooldown_base_secs: 5,
        created_at: chrono::Utc::now(),
    };
    db.upsert_pool(&pool).await.unwrap();

    let drive = DriveRecord {
        drive_id: drive_id.into(),
        drive_name: "FaultDrive".into(),
        account_id: acc_primary.id.clone(),
        watch_account_id: String::new(),
        pool_id: pool.id.clone(),
        pull_concurrency_mode: "auto".into(),
        pull_concurrency: 0,
        pull_stream_cap: 0,
        pull_calibrated_at: None,
        remark: String::new(),
        is_team_drive: true,
        start_page_token: String::new(),
        watch_channel_id: String::new(),
        watch_resource_id: String::new(),
        watch_expiration: None,
        last_full_sync_at: None,
        last_inc_sync_at: None,
        total_nodes: 0,
    };
    db.upsert_drive(&drive).await.unwrap();

    let gdrive =
        crate::gdrive::GoogleDriveHub::new_with_base_urls("", 500.0, base_url, base_url).unwrap();
    gdrive.set_retry_backoff_ms(0);
    gdrive.seed_test_access_token(&acc_w1.id, "tok_w1");
    gdrive.seed_test_access_token(&acc_w2.id, "tok_w2");
    let dispatcher = crate::integrations::IntegrationDispatcher::new().unwrap();
    (
        SyncCoordinator::new(db.clone(), gdrive, dispatcher),
        acc_w1,
        acc_w2,
    )
}

fn assert_fault_health(
    coord: &SyncCoordinator,
    acc_w1: &GoogleAccount,
    acc_w2: &GoogleAccount,
    fault: WriteFaultKind,
) {
    let snaps = coord
        .gdrive
        .get_account_health_snapshots(&[acc_w1.clone(), acc_w2.clone()]);
    let s1 = snaps.iter().find(|s| s.account_id == acc_w1.id).unwrap();
    let s2 = snaps.iter().find(|s| s.account_id == acc_w2.id).unwrap();
    assert!(s1.total_errors >= 1, "expected error recorded on acc_w1");
    assert!(
        s2.total_requests >= 1,
        "expected failover success on acc_w2"
    );
    assert_eq!(s2.total_errors, 0, "expected acc_w2 to stay error-free");
    match fault {
        WriteFaultKind::Forbidden403 => {
            assert!(s1.consecutive_failures >= 1);
        }
        WriteFaultKind::RateLimit429 => {
            assert_eq!(s1.status, "cooling");
            assert!(s1.cooldown_remaining_secs > 0);
        }
        WriteFaultKind::AuthDead401 => {
            assert_eq!(s1.status, "dead");
            assert!(s1.dead_reason.is_some());
        }
    }
}

async fn run_mkdir_cloud_fault_case(fault: WriteFaultKind) {
    use axum::{http::HeaderMap, routing::post, Json, Router};
    use std::sync::atomic::{AtomicUsize, Ordering};
    use std::sync::Arc;

    let tmp = tempfile::tempdir().unwrap();
    let db = Database::open(&tmp.path().join("mkdir_fault.db")).unwrap();
    let w1_hits = Arc::new(AtomicUsize::new(0));
    let w2_hits = Arc::new(AtomicUsize::new(0));
    let seq = Arc::new(AtomicUsize::new(0));

    let app = Router::new()
        .route(
            "/token",
            post(|| async {
                (
                    axum::http::StatusCode::BAD_REQUEST,
                    Json(serde_json::json!({ "error": "invalid_grant" })),
                )
            }),
        )
        .route(
            "/drive/v3/files",
            post({
                let w1_hits = w1_hits.clone();
                let w2_hits = w2_hits.clone();
                let seq = seq.clone();
                move |headers: HeaderMap, Json(body): Json<serde_json::Value>| {
                    let w1_hits = w1_hits.clone();
                    let w2_hits = w2_hits.clone();
                    let seq = seq.clone();
                    async move {
                        let auth = headers
                            .get(axum::http::header::AUTHORIZATION)
                            .and_then(|v| v.to_str().ok())
                            .unwrap_or("");
                        if auth == "Bearer tok_w1" {
                            w1_hits.fetch_add(1, Ordering::SeqCst);
                            return fault_http_response(fault);
                        }
                        w2_hits.fetch_add(1, Ordering::SeqCst);
                        let n = seq.fetch_add(1, Ordering::SeqCst) + 1;
                        let name = body
                            .get("name")
                            .and_then(|v| v.as_str())
                            .unwrap_or("folder");
                        (
                            axum::http::StatusCode::OK,
                            Json(serde_json::json!({
                                "id": format!("mk_dir_{}", n),
                                "name": name,
                                "parents": ["drv_mk"],
                                "mimeType": "application/vnd.google-apps.folder",
                                "modifiedTime": "2026-01-01T00:00:00Z"
                            })),
                        )
                    }
                }
            }),
        );

    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    let srv = tokio::spawn(async move {
        let _ = axum::serve(listener, app).await;
    });

    let base_url = format!("http://{}", addr);
    let (coord, acc_w1, acc_w2) = setup_failover_pool_coord(&db, "drv_mk", &base_url).await;

    let entry = mkdir(
        &coord,
        &FmMkdirReq {
            medium: "gdrive".into(),
            drive_id: "drv_mk".into(),
            parent_id: "drv_mk".into(),
            parent_path: String::new(),
            name: "Season 1".into(),
        },
    )
    .await
    .unwrap();
    assert_eq!(entry.id, "mk_dir_1");
    assert!(db.get_node("mk_dir_1").await.unwrap().is_some());
    let w1_after_first = w1_hits.load(Ordering::SeqCst);
    assert!(w1_after_first >= 1);
    assert_eq!(w2_hits.load(Ordering::SeqCst), 1);
    assert_fault_health(&coord, &acc_w1, &acc_w2, fault);

    // Follow-up write confirms acc_w1 stays skipped after WriteDenied, RateLimited, or AuthDead.
    let entry2 = mkdir(
        &coord,
        &FmMkdirReq {
            medium: "gdrive".into(),
            drive_id: "drv_mk".into(),
            parent_id: "drv_mk".into(),
            parent_path: String::new(),
            name: "Season 2".into(),
        },
    )
    .await
    .unwrap();
    srv.abort();

    assert_eq!(entry2.id, "mk_dir_2");
    assert_eq!(w1_hits.load(Ordering::SeqCst), w1_after_first);
    assert_eq!(w2_hits.load(Ordering::SeqCst), 2);
}

#[tokio::test]
async fn test_mkdir_cloud_pooled_failover_on_403_429_401() {
    run_mkdir_cloud_fault_case(WriteFaultKind::Forbidden403).await;
    run_mkdir_cloud_fault_case(WriteFaultKind::RateLimit429).await;
    run_mkdir_cloud_fault_case(WriteFaultKind::AuthDead401).await;
}

async fn run_delete_cloud_fault_case(fault: WriteFaultKind) {
    use axum::{
        extract::Path as AxumPath,
        http::HeaderMap,
        routing::{patch, post},
        Json, Router,
    };
    use std::sync::atomic::{AtomicUsize, Ordering};
    use std::sync::Arc;

    let tmp = tempfile::tempdir().unwrap();
    let db = Database::open(&tmp.path().join("del_fault.db")).unwrap();
    let w1_hits = Arc::new(AtomicUsize::new(0));
    let w2_hits = Arc::new(AtomicUsize::new(0));

    let app = Router::new()
        .route(
            "/token",
            post(|| async {
                (
                    axum::http::StatusCode::BAD_REQUEST,
                    Json(serde_json::json!({ "error": "invalid_grant" })),
                )
            }),
        )
        .route(
            "/drive/v3/files/:id",
            patch({
                let w1_hits = w1_hits.clone();
                let w2_hits = w2_hits.clone();
                move |AxumPath(id): AxumPath<String>, headers: HeaderMap| {
                    let w1_hits = w1_hits.clone();
                    let w2_hits = w2_hits.clone();
                    async move {
                        let auth = headers
                            .get(axum::http::header::AUTHORIZATION)
                            .and_then(|v| v.to_str().ok())
                            .unwrap_or("");
                        if auth == "Bearer tok_w1" {
                            w1_hits.fetch_add(1, Ordering::SeqCst);
                            return fault_http_response(fault);
                        }
                        w2_hits.fetch_add(1, Ordering::SeqCst);
                        (
                            axum::http::StatusCode::OK,
                            Json(serde_json::json!({ "id": id, "trashed": true })),
                        )
                    }
                }
            }),
        );

    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    let srv = tokio::spawn(async move {
        let _ = axum::serve(listener, app).await;
    });

    let base_url = format!("http://{}", addr);
    let (coord, acc_w1, acc_w2) = setup_failover_pool_coord(&db, "drv_del", &base_url).await;
    let drive = db.get_drive("drv_del").await.unwrap().unwrap();
    let make_file = |id: &str, name: &str| CloudNode {
        id: id.into(),
        drive_id: "drv_del".into(),
        parent_id: "drv_del".into(),
        name: name.into(),
        mime_type: "video/x-matroska".into(),
        is_dir: false,
        size: 100,
        md5_checksum: String::new(),
        modified_time: 1,
        shortcut_target_id: String::new(),
        shortcut_target_mime: String::new(),
        trashed: false,
    };
    db.replace_drive_tree(
        &drive,
        &[make_file("del_1", "a.mkv"), make_file("del_2", "b.mkv")],
    )
    .await
    .unwrap();

    let res = delete_items(
        &coord,
        &FmDeleteReq {
            medium: "gdrive".into(),
            drive_id: "drv_del".into(),
            item_ids: vec!["del_1".into(), "del_2".into()],
        },
    )
    .await
    .unwrap();
    srv.abort();

    assert_eq!(res.succeeded, 2);
    assert_eq!(res.failed, 0);
    assert!(res.errors.is_empty());
    assert!(db.get_node("del_1").await.unwrap().is_none());
    assert!(db.get_node("del_2").await.unwrap().is_none());
    assert!(w1_hits.load(Ordering::SeqCst) >= 1);
    assert_eq!(w2_hits.load(Ordering::SeqCst), 2);
    assert_fault_health(&coord, &acc_w1, &acc_w2, fault);
}

#[tokio::test]
async fn test_delete_cloud_items_pooled_failover_on_403_429_401() {
    run_delete_cloud_fault_case(WriteFaultKind::Forbidden403).await;
    run_delete_cloud_fault_case(WriteFaultKind::RateLimit429).await;
    run_delete_cloud_fault_case(WriteFaultKind::AuthDead401).await;
}

#[tokio::test]
async fn test_local_to_cloud_move_reports_unlink_failure_and_preserves_uploaded_node() {
    use axum::{
        http::{header, StatusCode},
        routing::{post, put},
        Json, Router,
    };
    use std::sync::Arc;

    let tmp = tempfile::tempdir().unwrap();
    let data_dir = tmp.path().join("data");
    let local_root = tmp.path().join("media");
    std::fs::create_dir_all(&data_dir).unwrap();
    std::fs::create_dir_all(&local_root).unwrap();

    let local_file = local_root.join("locked.mkv");
    std::fs::write(&local_file, b"sample-data").unwrap();

    #[cfg(windows)]
    {
        let mut perms = std::fs::metadata(&local_file).unwrap().permissions();
        perms.set_readonly(true);
        std::fs::set_permissions(&local_file, perms).unwrap();
    }

    let db = Database::open(&data_dir.join("local_move_unlink_err.db")).unwrap();
    let mut cfg = db.load_config().unwrap();
    cfg.file_manager_roots.push(FileManagerRoot {
        id: "r-media".into(),
        name: "Media".into(),
        path: local_root.to_string_lossy().to_string(),
    });
    db.save_config(&cfg).await.unwrap();

    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    let base_url = format!("http://{}", addr);
    let session_url = format!("{}/upload/session/1", base_url);
    let local_file_for_srv = Arc::new(local_file.clone());

    let app = Router::new()
        .route(
            "/upload/drive/v3/files",
            post({
                let session_url = session_url.clone();
                move || {
                    let session_url = session_url.clone();
                    async move {
                        (
                            StatusCode::OK,
                            [(header::LOCATION, session_url)],
                            String::new(),
                        )
                    }
                }
            }),
        )
        .route(
            "/upload/session/1",
            put({
                let local_file_for_srv = local_file_for_srv.clone();
                move || {
                    let local_file_for_srv = local_file_for_srv.clone();
                    async move {
                        // Remove the source file on Unix after bytes are uploaded so
                        // tokio::fs::remove_file fails deterministically even as root.
                        #[cfg(not(windows))]
                        {
                            let _ = std::fs::remove_file(&*local_file_for_srv);
                        }
                        let _ = &local_file_for_srv;
                        (
                            StatusCode::OK,
                            Json(serde_json::json!({
                                "id": "uploaded_node_1",
                                "name": "locked.mkv",
                                "parents": ["drv_up"],
                                "mimeType": "video/x-matroska",
                                "size": "11",
                                "modifiedTime": "2026-01-01T00:00:00Z"
                            })),
                        )
                    }
                }
            }),
        );

    let srv = tokio::spawn(async move {
        let _ = axum::serve(listener, app).await;
    });

    let (coord, _, _) = setup_failover_pool_coord(&db, "drv_up", &base_url).await;
    let res = transfer_items(
        &coord,
        &FmTransferReq {
            src_medium: "local".into(),
            src_drive_id: String::new(),
            item_ids: vec![local_file.to_string_lossy().to_string()],
            dst_medium: "gdrive".into(),
            dst_drive_id: "drv_up".into(),
            dst_folder_id: "drv_up".into(),
            dst_path: String::new(),
            delete_source: false,
        },
        true,
    )
    .await
    .unwrap();
    srv.abort();

    #[cfg(windows)]
    {
        if local_file.exists() {
            let mut perms = std::fs::metadata(&local_file).unwrap().permissions();
            perms.set_readonly(false);
            let _ = std::fs::set_permissions(&local_file, perms);
        }
    }

    assert_eq!(res.succeeded, 0);
    assert_eq!(res.failed, 1);
    assert_eq!(res.errors.len(), 1);
    assert!(
        res.errors[0].contains("已上传")
            && res.errors[0].contains("删除本地源文件")
            && res.errors[0].contains("失败"),
        "expected explicit local unlink failure message, got: {:?}",
        res.errors
    );
    let saved = db.get_node("uploaded_node_1").await.unwrap();
    assert!(
        saved.is_some(),
        "uploaded cloud node must still be persisted in SQLite"
    );
}

#[test]
fn test_atomic_copy_file_no_clobber_preserves_existing_and_cleans_tmp_on_error() {
    let tmp = tempfile::tempdir().unwrap();
    let src_dir = tmp.path().join("src");
    let dst_dir = tmp.path().join("dst");
    std::fs::create_dir_all(&src_dir).unwrap();
    std::fs::create_dir_all(&dst_dir).unwrap();

    let src_file = src_dir.join("movie.mkv");
    let dst_file = dst_dir.join("movie.mkv");
    std::fs::write(&src_file, b"SOURCE_PAYLOAD").unwrap();

    crate::path_utils::atomic_copy_file_no_clobber(&src_file, &dst_file).unwrap();
    assert_eq!(std::fs::read(&dst_file).unwrap(), b"SOURCE_PAYLOAD");

    std::fs::write(&src_file, b"NEW_PAYLOAD").unwrap();
    let collision_err = crate::path_utils::atomic_copy_file_no_clobber(&src_file, &dst_file)
        .expect_err("existing destination must not be overwritten");
    assert_eq!(collision_err.kind(), std::io::ErrorKind::AlreadyExists);
    assert_eq!(std::fs::read(&dst_file).unwrap(), b"SOURCE_PAYLOAD");

    let missing_src = src_dir.join("missing.mkv");
    let failed_dst = dst_dir.join("failed.mkv");
    let missing_err = crate::path_utils::atomic_copy_file_no_clobber(&missing_src, &failed_dst)
        .expect_err("missing source must fail");
    assert_eq!(missing_err.kind(), std::io::ErrorKind::NotFound);
    assert!(!failed_dst.exists());

    let leftover_tmps: Vec<_> = std::fs::read_dir(&dst_dir)
        .unwrap()
        .flatten()
        .filter(|e| {
            let n = e.file_name().to_string_lossy().to_string();
            n.starts_with(crate::path_utils::ATOMIC_TMP_FILE_PREFIX)
                && n.ends_with(crate::path_utils::ATOMIC_TMP_FILE_SUFFIX)
        })
        .collect();
    assert!(
        leftover_tmps.is_empty(),
        "no-clobber atomic copy must clean up sibling temp files on collision or error: {:?}",
        leftover_tmps
    );
}

#[test]
fn test_atomic_copy_file_no_clobber_cancellable_aborts_mid_copy_and_cleans_tmp() {
    let tmp = tempfile::tempdir().unwrap();
    let src_dir = tmp.path().join("src");
    let dst_dir = tmp.path().join("dst");
    std::fs::create_dir_all(&src_dir).unwrap();
    std::fs::create_dir_all(&dst_dir).unwrap();

    let src_file = src_dir.join("large.mkv");
    let dst_file = dst_dir.join("large.mkv");
    let payload = vec![0xABu8; crate::path_utils::ATOMIC_COPY_CHUNK_BYTES * 2 + 123];
    std::fs::write(&src_file, &payload).unwrap();

    // Check 1 is upfront before open; check 2 is before chunk 1; check 3 cancels before chunk 2.
    let mut checks = 0usize;
    let err =
        crate::path_utils::atomic_copy_file_no_clobber_cancellable(&src_file, &dst_file, || {
            checks += 1;
            checks >= 3
        })
        .expect_err("mid-copy cancellation must abort copy");
    assert_eq!(err.kind(), std::io::ErrorKind::Interrupted);
    assert_eq!(checks, 3);
    assert!(
        !dst_file.exists(),
        "cancelled copy must not leave partial destination file"
    );

    let leftover_tmps: Vec<_> = std::fs::read_dir(&dst_dir)
        .unwrap()
        .flatten()
        .filter(|e| {
            let n = e.file_name().to_string_lossy().to_string();
            n.starts_with(crate::path_utils::ATOMIC_TMP_FILE_PREFIX)
                && n.ends_with(crate::path_utils::ATOMIC_TMP_FILE_SUFFIX)
        })
        .collect();
    assert!(
        leftover_tmps.is_empty(),
        "cancelled copy must clean up sibling temp file: {:?}",
        leftover_tmps
    );
}

#[tokio::test]
async fn test_cross_fs_move_cancellation_preserves_source() {
    use std::sync::atomic::{AtomicBool, Ordering};

    let tmp = tempfile::tempdir().unwrap();
    let data_dir = tmp.path().join("data");
    let root = tmp.path().join("media");
    let src_dir = root.join("src");
    let dst_dir = root.join("dst");
    let nested_dir = src_dir.join("folder");
    std::fs::create_dir_all(&data_dir).unwrap();
    std::fs::create_dir_all(&nested_dir).unwrap();
    std::fs::create_dir_all(&dst_dir).unwrap();

    let src_file = src_dir.join("ep01.mkv");
    std::fs::write(&src_file, b"KEEP_ME").unwrap();
    let nested_file = nested_dir.join("ep02.mkv");
    std::fs::write(&nested_file, b"KEEP_DIR").unwrap();

    // Post-copy source removal must abort when cancelled, preserving both files and directories.
    let cancelled = AtomicBool::new(true);
    let file_err = local::remove_moved_local_source_cancellable(&src_file, false, &cancelled)
        .expect_err("cancelled move must not delete source file");
    assert!(
        is_blocking_fs_timeout_error(&file_err.to_string()),
        "expected timeout error, got: {}",
        file_err
    );
    assert!(src_file.exists(), "source file must remain intact");

    let dir_err = local::remove_moved_local_source_cancellable(&nested_dir, true, &cancelled)
        .expect_err("cancelled move must not delete source directory");
    assert!(
        is_blocking_fs_timeout_error(&dir_err.to_string()),
        "expected timeout error, got: {}",
        dir_err
    );
    assert!(
        nested_file.exists(),
        "source directory contents must remain intact"
    );

    // Cross-FS fallback triggered when rename fails while cancel flips true must preserve source.
    let db = Database::open(&data_dir.join("move_cancel.db")).unwrap();
    let mut cfg = db.load_config().unwrap();
    cfg.file_manager_roots.push(FileManagerRoot {
        id: "r-media".into(),
        name: "Media".into(),
        path: root.to_string_lossy().to_string(),
    });
    db.save_config(&cfg).await.unwrap();
    let gdrive = crate::gdrive::GoogleDriveHub::new("", 4.0).unwrap();
    let dispatcher = crate::integrations::IntegrationDispatcher::new().unwrap();
    let coord = SyncCoordinator::new(db, gdrive, dispatcher);
    let allowed_roots = vec![crate::path_utils::canonicalize_clean(&root).unwrap()];

    let dst_file = dst_dir.join("ep01.mkv");
    let item = local::LocalTransferItem {
        raw: src_file.to_string_lossy().to_string(),
        src: src_file.clone(),
        dst: dst_file.clone(),
        fname: std::ffi::OsString::from("ep01.mkv"),
    };
    let cancel_flag = AtomicBool::new(false);
    let mut out = FmOpResult {
        succeeded: 0,
        failed: 0,
        messages: Vec::new(),
        errors: Vec::new(),
    };
    local::execute_local_move_item_with_rename_cancellable(
        &coord,
        &item,
        false,
        &allowed_roots,
        &mut out,
        &cancel_flag,
        |_src, _dst| {
            cancel_flag.store(true, Ordering::Release);
            Err(std::io::Error::other("simulated EXDEV"))
        },
    );
    assert_eq!(out.succeeded, 0);
    assert_eq!(out.failed, 1);
    assert!(
        out.errors
            .iter()
            .any(|e| e.contains(BLOCKING_FS_TIMEOUT_PREFIX)),
        "expected timeout cancellation error in out.errors, got: {:?}",
        out.errors
    );
    assert!(
        src_file.exists(),
        "source file must remain after cancelled fallback"
    );
    assert!(
        !dst_file.exists(),
        "destination file must not exist after cancelled fallback"
    );
}
