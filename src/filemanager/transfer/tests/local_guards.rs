use super::super::super::*;
use super::super::*;
use crate::db::Database;
use crate::engine::SyncCoordinator;
use crate::models::*;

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

    // mkdir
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

    // save_file_content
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

    // list_directory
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

    // rename_item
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

    // transfer_items (local copy into sub/)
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

    // delete_items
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
async fn test_local_transfer_mkdir_invalid_names_dedup_delete_and_dir_copy_cleanup() {
    use std::ffi::OsString;
    use std::sync::atomic::AtomicBool;

    let tmp = tempfile::tempdir().unwrap();
    let data_dir = tmp.path().join("data");
    let root = tmp.path().join("media");
    let src_dir = root.join("src");
    let dst_dir = root.join("dst");
    std::fs::create_dir_all(&data_dir).unwrap();
    std::fs::create_dir_all(&src_dir).unwrap();
    std::fs::create_dir_all(&dst_dir).unwrap();

    let db = Database::open(&data_dir.join("transfer_edges.db")).unwrap();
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

    // mkdir rejects invalid and traversal folder names upfront.
    for bad_name in ["", " ", ".", "..", "a/b", "a\\b", "bad\0dir"] {
        let err = mkdir(
            &coord,
            &FmMkdirReq {
                medium: "local".into(),
                drive_id: String::new(),
                parent_path: root.to_string_lossy().to_string(),
                parent_id: String::new(),
                name: bad_name.into(),
            },
        )
        .await
        .unwrap_err();
        assert!(err.to_string().contains("不合法"));
    }

    // Duplicate local paths in delete_items are deduplicated cleanly without spurious failure.
    let dup_target = root.join("dup.txt");
    std::fs::write(&dup_target, b"DATA").unwrap();
    let dup_str = dup_target.to_string_lossy().to_string();
    let del_res = delete_items(
        &coord,
        &FmDeleteReq {
            medium: "local".into(),
            drive_id: String::new(),
            item_ids: vec![dup_str.clone(), format!(" {} ", dup_str)],
        },
    )
    .await
    .unwrap();
    assert_eq!(del_res.succeeded, 1);
    assert_eq!(del_res.failed, 0);
    assert!(!dup_target.exists());

    // Directory copy must not merge into an existing destination directory.
    let src_folder = src_dir.join("ShowA");
    let existing_dst_folder = dst_dir.join("ShowA");
    std::fs::create_dir_all(&src_folder).unwrap();
    std::fs::create_dir_all(&existing_dst_folder).unwrap();
    std::fs::write(src_folder.join("new.mkv"), b"NEW").unwrap();
    std::fs::write(existing_dst_folder.join("orig.mkv"), b"ORIG").unwrap();

    let allowed_roots = super::super::super::security::collect_allowed_local_roots(&coord)
        .await
        .unwrap();
    let item = local::LocalTransferItem {
        raw: src_folder.to_string_lossy().to_string(),
        src: src_folder.clone(),
        dst: existing_dst_folder.clone(),
        fname: OsString::from("ShowA"),
    };
    let mut out = FmOpResult {
        succeeded: 0,
        failed: 0,
        messages: Vec::new(),
        errors: Vec::new(),
    };
    let not_cancelled = AtomicBool::new(false);
    local::execute_local_move_item_with_rename_cancellable(
        &coord,
        &item,
        true,
        &allowed_roots,
        &mut out,
        &not_cancelled,
        |_, _| Err(std::io::Error::other("simulated EXDEV")),
    );
    assert_eq!(out.succeeded, 0);
    assert_eq!(out.failed, 1);
    assert!(out.errors[0].contains("拒绝覆盖"));
    assert!(src_folder.join("new.mkv").exists());
    assert!(existing_dst_folder.join("orig.mkv").exists());
    assert!(!existing_dst_folder.join("new.mkv").exists());

    // Partial directory copy failure cleans up the freshly created destination directory.
    #[cfg(unix)]
    {
        use std::os::unix::fs::symlink;
        let outside = tmp.path().join("outside_secret.txt");
        std::fs::write(&outside, b"SECRET").unwrap();

        let partial_src = src_dir.join("PartialShow");
        std::fs::create_dir_all(&partial_src).unwrap();
        std::fs::write(partial_src.join("01_ok.mkv"), b"OK").unwrap();
        symlink(&outside, partial_src.join("02_escape.mkv")).unwrap();

        let partial_dst = dst_dir.join("PartialShow");
        let partial_item = local::LocalTransferItem {
            raw: partial_src.to_string_lossy().to_string(),
            src: partial_src.clone(),
            dst: partial_dst.clone(),
            fname: OsString::from("PartialShow"),
        };
        let mut partial_out = FmOpResult {
            succeeded: 0,
            failed: 0,
            messages: Vec::new(),
            errors: Vec::new(),
        };
        local::execute_local_move_item_with_rename_cancellable(
            &coord,
            &partial_item,
            true,
            &allowed_roots,
            &mut partial_out,
            &not_cancelled,
            |_, _| Err(std::io::Error::other("simulated EXDEV")),
        );
        assert_eq!(partial_out.succeeded, 0);
        assert_eq!(partial_out.failed, 1);
        assert!(
            !partial_dst.exists(),
            "failed directory copy must clean up partially created destination directory"
        );
        assert!(partial_src.join("01_ok.mkv").exists());
    }

    coord.shutdown_log_writer().await;
}
