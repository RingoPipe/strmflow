mod common;

use axum::http::StatusCode;
use common::TestHarness;
use futures::StreamExt;
use strmflow::filemanager::{
    execute_batch_rename, notify_refresh_paths, open_raw_stream, preview_batch_rename,
    preview_file, rename_item, save_file_content, transfer_items, FmBatchRenameExecuteReq,
    FmBatchRenameItemInput, FmBatchRenamePreviewReq, FmBatchRenameRule, FmNotifyRefreshReq,
    FmPreviewQuery, FmRenameReq, FmSaveContentReq, FmTransferReq,
};
use strmflow::models::{CloudNode, EmbyServerConfig, FileManagerRoot, RcloneTarget};
use tempfile::TempDir;

struct BridgeFixture {
    media_root: std::path::PathBuf,
    harness: TestHarness,
    // Keep TempDir last so SQLite/coordinator drop before directory cleanup on Windows.
    _media_dir: TempDir,
}

impl BridgeFixture {
    async fn new() -> Self {
        let media_dir = TempDir::new().expect("create media temp dir");
        let media_root = media_dir.path().join("media");
        std::fs::create_dir_all(&media_root).expect("create media root dir");
        let harness = TestHarness::new_with_allowed_local_roots(vec![media_root.clone()]).await;

        let mut cfg = harness.db.load_config().expect("load default config");
        cfg.logging.log_save_enabled = false;
        cfg.file_manager_roots.push(FileManagerRoot {
            id: "fmroot-media".into(),
            name: "Media".into(),
            path: media_root.to_string_lossy().to_string(),
        });
        harness.db.save_config(&cfg).await.expect("save config");
        harness.coord.update_logging_config(cfg.logging.clone());

        Self {
            media_root,
            harness,
            _media_dir: media_dir,
        }
    }

    async fn seed_writable_drive(&self, drive_id: &str, acc_id: &str) {
        self.seed_writable_drive_with_token(drive_id, acc_id, "")
            .await;
    }

    async fn seed_writable_drive_with_token(&self, drive_id: &str, acc_id: &str, token: &str) {
        let mut acc = self.harness.seed_account(acc_id).await;
        acc.read_only_lock = false;
        self.harness
            .db
            .upsert_account(&acc)
            .await
            .expect("make account writable");
        self.harness.seed_drive(drive_id, acc_id, token).await;
    }

    async fn upsert_node(&self, node: CloudNode) {
        self.harness
            .db
            .upsert_node(&node)
            .await
            .expect("upsert cloud node");
    }
}

fn make_cloud_node(
    id: &str,
    drive_id: &str,
    parent_id: &str,
    name: &str,
    is_dir: bool,
    size: i64,
) -> CloudNode {
    CloudNode {
        id: id.into(),
        drive_id: drive_id.into(),
        parent_id: parent_id.into(),
        name: name.into(),
        mime_type: if is_dir {
            "application/vnd.google-apps.folder".into()
        } else {
            "application/octet-stream".into()
        },
        is_dir,
        size,
        md5_checksum: String::new(),
        modified_time: 1_700_000_000,
        trashed: false,
        shortcut_target_id: String::new(),
        shortcut_target_mime: String::new(),
    }
}

fn make_rclone_target(id: &str, host: &str) -> RcloneTarget {
    RcloneTarget {
        id: id.into(),
        name: "MockRclone".into(),
        enabled: true,
        host: host.into(),
        endpoint: "/vfs/refresh".into(),
        username: String::new(),
        password: String::new(),
        clear_password: false,
        timeout_seconds: 10,
        wait_sync: true,
        mappings: Vec::new(),
        regex_mappings: Vec::new(),
    }
}

fn make_emby_server(id: &str, host: &str, api_key: &str) -> EmbyServerConfig {
    EmbyServerConfig {
        id: id.into(),
        name: "MockEmby".into(),
        server_type: strmflow::models::MediaServerType::Emby,
        enabled: true,
        host: host.into(),
        public_host: String::new(),
        api_key: api_key.into(),
        time_delay: 0,
        refresh_on_strm: true,
        refresh_on_metadata: true,
        refresh_on_wash: true,
        sync_subtitles_via_strm_assistant: false,
        path_mappings: Vec::new(),
    }
}

#[tokio::test]
async fn test_transfer_local_to_cloud_copy_and_move_with_rclone_refresh() {
    let fx = BridgeFixture::new().await;
    fx.seed_writable_drive("drv_up", "acc_up").await;
    fx.upsert_node(make_cloud_node(
        "fld_movies",
        "drv_up",
        "drv_up",
        "Movies",
        true,
        0,
    ))
    .await;

    let mut cfg = fx.harness.db.load_config().unwrap();
    cfg.rclone_targets
        .push(make_rclone_target("rc-1", &fx.harness.mock.base_url));
    fx.harness.db.save_config(&cfg).await.unwrap();

    let copy_src = fx.media_root.join("poster.nfo");
    let move_src = fx.media_root.join("subtitle.srt");
    std::fs::write(&copy_src, b"<movie><title>CopyTest</title></movie>").unwrap();
    std::fs::write(&move_src, b"1\n00:00:01,000 --> 00:00:02,000\nHello\n").unwrap();

    // Local-to-cloud copy preserves local source file
    let copy_req = FmTransferReq {
        src_medium: "local".into(),
        src_drive_id: String::new(),
        item_ids: vec![copy_src.to_string_lossy().to_string()],
        dst_medium: "gdrive".into(),
        dst_drive_id: "drv_up".into(),
        dst_path: String::new(),
        dst_folder_id: "fld_movies".into(),
        delete_source: false,
    };
    let copy_out = transfer_items(&fx.harness.coord, &copy_req, false)
        .await
        .expect("local-to-cloud copy must succeed");
    assert_eq!(copy_out.succeeded, 1, "errors: {:?}", copy_out.errors);
    assert_eq!(copy_out.failed, 0);
    assert!(copy_src.exists(), "copy must preserve local source file");
    assert_eq!(
        fx.harness.mock.uploaded_media("uploaded_1").as_deref(),
        Some(b"<movie><title>CopyTest</title></movie>".as_slice())
    );
    let uploaded_node = fx
        .harness
        .db
        .get_node("uploaded_1")
        .await
        .unwrap()
        .expect("uploaded node must be committed to DB");
    assert_eq!(uploaded_node.name, "poster.nfo");
    assert_eq!(uploaded_node.parent_id, "fld_movies");
    assert!(
        fx.harness.mock.count_requests("/vfs/refresh") >= 1,
        "upload must trigger Rclone refresh"
    );

    // Local-to-cloud move removes local source file after successful upload
    let move_req = FmTransferReq {
        item_ids: vec![move_src.to_string_lossy().to_string()],
        ..copy_req
    };
    let move_out = transfer_items(&fx.harness.coord, &move_req, true)
        .await
        .expect("local-to-cloud move must succeed");
    assert_eq!(move_out.succeeded, 1, "errors: {:?}", move_out.errors);
    assert_eq!(move_out.failed, 0);
    assert!(
        !move_src.exists(),
        "upload-move must remove local source file"
    );
    assert_eq!(
        fx.harness.mock.uploaded_media("uploaded_2").as_deref(),
        Some(b"1\n00:00:01,000 --> 00:00:02,000\nHello\n".as_slice())
    );

    fx.harness.coord.shutdown_log_writer().await;
}

#[tokio::test]
async fn test_transfer_cloud_to_local_file_and_200_file_folder_cap() {
    let fx = BridgeFixture::new().await;
    fx.seed_writable_drive("drv_dl", "acc_dl").await;

    // Seed single file
    fx.upsert_node(make_cloud_node(
        "file_single",
        "drv_dl",
        "drv_dl",
        "single.nfo",
        false,
        11,
    ))
    .await;
    fx.harness
        .mock
        .set_file_media("file_single", StatusCode::OK, b"SINGLE_BODY".to_vec());

    // Seed folder with 205 files to verify 200-file truncation cap
    fx.upsert_node(make_cloud_node(
        "fld_many", "drv_dl", "drv_dl", "BigPack", true, 0,
    ))
    .await;
    for i in 0..205usize {
        let fid = format!("pack_file_{:03}", i);
        let fname = format!("ep_{:03}.nfo", i);
        let payload = format!("body-{}", i).into_bytes();
        fx.upsert_node(make_cloud_node(
            &fid,
            "drv_dl",
            "fld_many",
            &fname,
            false,
            payload.len() as i64,
        ))
        .await;
        fx.harness
            .mock
            .set_file_media(&fid, StatusCode::OK, payload);
    }

    let dst_dir = fx.media_root.join("downloads");
    std::fs::create_dir_all(&dst_dir).unwrap();
    let req = FmTransferReq {
        src_medium: "gdrive".into(),
        src_drive_id: "drv_dl".into(),
        item_ids: vec!["file_single".into(), "fld_many".into()],
        dst_medium: "local".into(),
        dst_drive_id: String::new(),
        dst_path: dst_dir.to_string_lossy().to_string(),
        dst_folder_id: String::new(),
        delete_source: false,
    };

    let out = transfer_items(&fx.harness.coord, &req, false)
        .await
        .expect("cloud-to-local transfer must succeed");
    assert_eq!(out.succeeded, 2, "expected 1 file + 1 folder summary");
    assert_eq!(
        std::fs::read_to_string(dst_dir.join("single.nfo")).unwrap(),
        "SINGLE_BODY"
    );
    assert!(
        out.errors
            .iter()
            .any(|e| e.contains("单次目录下载上限 200 个文件")),
        "expected 200-file cap truncation note, got errors: {:?}",
        out.errors
    );
    let downloaded_count = std::fs::read_dir(dst_dir.join("BigPack")).unwrap().count();
    assert_eq!(
        downloaded_count, 200,
        "folder download must cap at exactly 200 files"
    );

    fx.harness.coord.shutdown_log_writer().await;
}

#[tokio::test]
async fn test_cloud_single_rename_and_batch_rename() {
    let fx = BridgeFixture::new().await;
    fx.seed_writable_drive("drv_ren", "acc_ren").await;
    fx.upsert_node(make_cloud_node(
        "fld_s1", "drv_ren", "drv_ren", "Show", true, 0,
    ))
    .await;
    fx.upsert_node(make_cloud_node(
        "f_one",
        "drv_ren",
        "fld_s1",
        "old_one.mkv",
        false,
        1024,
    ))
    .await;
    fx.upsert_node(make_cloud_node(
        "f_two",
        "drv_ren",
        "fld_s1",
        "old_two.mkv",
        false,
        2048,
    ))
    .await;

    let mut cfg = fx.harness.db.load_config().unwrap();
    cfg.rclone_targets
        .push(make_rclone_target("rc-ren", &fx.harness.mock.base_url));
    fx.harness.db.save_config(&cfg).await.unwrap();

    // Single cloud rename
    rename_item(
        &fx.harness.coord,
        &FmRenameReq {
            medium: "gdrive".into(),
            drive_id: "drv_ren".into(),
            item_id: "f_one".into(),
            new_name: "renamed_one.mkv".into(),
        },
    )
    .await
    .expect("single cloud rename must succeed");
    assert_eq!(
        fx.harness.db.get_node("f_one").await.unwrap().unwrap().name,
        "renamed_one.mkv"
    );
    assert!(fx
        .harness
        .mock
        .patch_requests()
        .iter()
        .any(|r| r.path == "/drive/v3/files/f_one"
            && r.body.as_ref().and_then(|b| b.get("name"))
                == Some(&serde_json::json!("renamed_one.mkv"))));

    // Cloud batch rename preview + execute
    let preview = preview_batch_rename(
        &fx.harness.coord,
        &FmBatchRenamePreviewReq {
            medium: "gdrive".into(),
            drive_id: "drv_ren".into(),
            items: vec![
                FmBatchRenameItemInput {
                    id: "f_one".into(),
                    name: "renamed_one.mkv".into(),
                    is_dir: false,
                    parent_id: "fld_s1".into(),
                },
                FmBatchRenameItemInput {
                    id: "f_two".into(),
                    name: "old_two.mkv".into(),
                    is_dir: false,
                    parent_id: "fld_s1".into(),
                },
            ],
            rule: FmBatchRenameRule {
                mode: "affix".into(),
                find: String::new(),
                replace: String::new(),
                use_regex: false,
                case_sensitive: false,
                include_ext: false,
                prefix: "S01_".into(),
                suffix: String::new(),
                trim_start: 0,
                trim_end: 0,
                title: String::new(),
                season: None,
                ep_offset: 0,
                ep_pad: 2,
                keep_tags: false,
                start_num: 1,
                step: 1,
                template: "{title} {num}{ext}".into(),
                template_tokens: Vec::new(),
                field_overrides: Default::default(),
            },
        },
    )
    .await
    .expect("batch rename preview must succeed");
    assert_eq!(preview.len(), 2);
    assert!(preview.iter().all(|r| r.changed && r.conflict.is_none()));

    let exec_out = execute_batch_rename(
        &fx.harness.coord,
        &FmBatchRenameExecuteReq {
            medium: "gdrive".into(),
            drive_id: "drv_ren".into(),
            items: preview,
        },
    )
    .await
    .expect("batch rename execute must succeed");
    assert_eq!(exec_out.succeeded, 2, "errors: {:?}", exec_out.errors);
    assert_eq!(exec_out.failed, 0);
    assert_eq!(
        fx.harness.db.get_node("f_one").await.unwrap().unwrap().name,
        "S01_renamed_one.mkv"
    );
    assert_eq!(
        fx.harness.db.get_node("f_two").await.unwrap().unwrap().name,
        "S01_old_two.mkv"
    );
    assert!(fx.harness.mock.count_requests("/vfs/refresh") >= 2);

    fx.harness.coord.shutdown_log_writer().await;
}

#[tokio::test]
async fn test_cloud_preview_save_and_raw_stream_32mb_cap() {
    let fx = BridgeFixture::new().await;
    fx.seed_writable_drive("drv_prev", "acc_prev").await;
    fx.upsert_node(make_cloud_node(
        "nfo_1",
        "drv_prev",
        "drv_prev",
        "movie.nfo",
        false,
        24,
    ))
    .await;
    fx.harness.mock.set_file_media(
        "nfo_1",
        StatusCode::OK,
        b"<movie><title>V1</title></movie>".to_vec(),
    );

    fx.upsert_node(make_cloud_node(
        "img_ok",
        "drv_prev",
        "drv_prev",
        "poster.png",
        false,
        8,
    ))
    .await;
    fx.harness
        .mock
        .set_file_media("img_ok", StatusCode::OK, b"\x89PNG\r\n\x1a\n".to_vec());

    let over_32mb: usize = 32 * 1024 * 1024 + 1024;
    fx.upsert_node(make_cloud_node(
        "big_meta",
        "drv_prev",
        "drv_prev",
        "huge_meta.jpg",
        false,
        over_32mb as i64,
    ))
    .await;
    fx.upsert_node(make_cloud_node(
        "big_cl",
        "drv_prev",
        "drv_prev",
        "huge_cl.jpg",
        false,
        128,
    ))
    .await;
    fx.harness
        .mock
        .set_file_media_stream("big_cl", StatusCode::OK, over_32mb, false);

    fx.upsert_node(make_cloud_node(
        "big_chunked",
        "drv_prev",
        "drv_prev",
        "huge_chunked.jpg",
        false,
        128,
    ))
    .await;
    fx.harness
        .mock
        .set_file_media_stream("big_chunked", StatusCode::OK, over_32mb, true);

    // Preview cloud text file
    let prev = preview_file(
        &fx.harness.coord,
        &FmPreviewQuery {
            medium: "gdrive".into(),
            drive_id: "drv_prev".into(),
            item_id: "nfo_1".into(),
        },
    )
    .await
    .expect("preview cloud nfo must succeed");
    assert_eq!(prev.preview_kind, "text");
    assert!(prev.editable);
    assert_eq!(prev.content, "<movie><title>V1</title></movie>");

    // Save cloud file content
    save_file_content(
        &fx.harness.coord,
        &FmSaveContentReq {
            medium: "gdrive".into(),
            drive_id: "drv_prev".into(),
            item_id: "nfo_1".into(),
            content: "<movie><title>V2</title></movie>".into(),
        },
    )
    .await
    .expect("save cloud nfo must succeed");
    assert_eq!(
        fx.harness.mock.uploaded_media("nfo_1").as_deref(),
        Some(b"<movie><title>V2</title></movie>".as_slice())
    );
    let prev_v2 = preview_file(
        &fx.harness.coord,
        &FmPreviewQuery {
            medium: "gdrive".into(),
            drive_id: "drv_prev".into(),
            item_id: "nfo_1".into(),
        },
    )
    .await
    .expect("re-preview after save must succeed");
    assert_eq!(prev_v2.content, "<movie><title>V2</title></movie>");

    // Happy-path raw stream
    let (body, ctype) = open_raw_stream(
        &fx.harness.coord,
        &FmPreviewQuery {
            medium: "gdrive".into(),
            drive_id: "drv_prev".into(),
            item_id: "img_ok".into(),
        },
    )
    .await
    .expect("open_raw_stream must succeed for small png");
    assert_eq!(ctype, "image/png");
    let raw_bytes = axum::body::to_bytes(body, 1024).await.unwrap();
    assert_eq!(raw_bytes.as_ref(), b"\x89PNG\r\n\x1a\n");

    // 32 MB cap via DB node.size
    let err_meta = open_raw_stream(
        &fx.harness.coord,
        &FmPreviewQuery {
            medium: "gdrive".into(),
            drive_id: "drv_prev".into(),
            item_id: "big_meta".into(),
        },
    )
    .await
    .expect_err("node.size > 32MB must be rejected");
    assert!(err_meta.to_string().contains("32MB"));

    // 32 MB cap via Content-Length header
    let err_cl = open_raw_stream(
        &fx.harness.coord,
        &FmPreviewQuery {
            medium: "gdrive".into(),
            drive_id: "drv_prev".into(),
            item_id: "big_cl".into(),
        },
    )
    .await
    .expect_err("Content-Length > 32MB must be rejected");
    assert!(err_cl.to_string().contains("32MB"));

    // 32 MB cap enforced mid-stream when Content-Length is omitted
    let (chunked_body, _) = open_raw_stream(
        &fx.harness.coord,
        &FmPreviewQuery {
            medium: "gdrive".into(),
            drive_id: "drv_prev".into(),
            item_id: "big_chunked".into(),
        },
    )
    .await
    .expect("chunked stream opens before body exceeds 32MB");
    let mut data_stream = chunked_body.into_data_stream();
    let mut saw_cap_err = false;
    while let Some(item) = data_stream.next().await {
        if let Err(e) = item {
            assert!(
                e.to_string().contains("32MB"),
                "unexpected stream error: {}",
                e
            );
            saw_cap_err = true;
            break;
        }
    }
    assert!(
        saw_cap_err,
        "chunked stream exceeding 32MB must abort with 32MB error"
    );

    fx.harness.coord.shutdown_log_writer().await;
}

#[tokio::test]
async fn test_local_copy_depth_limit_64() {
    let fx = BridgeFixture::new().await;
    let deep_root = fx.media_root.join("s");
    let dst_root = fx.media_root.join("d");
    std::fs::create_dir_all(&dst_root).unwrap();

    let mut cur = deep_root.clone();
    for _ in 0..66usize {
        cur = cur.join("a");
    }
    std::fs::create_dir_all(&cur).unwrap();
    std::fs::write(cur.join("f"), "too-deep").unwrap();

    let req = FmTransferReq {
        src_medium: "local".into(),
        src_drive_id: String::new(),
        item_ids: vec![deep_root.to_string_lossy().to_string()],
        dst_medium: "local".into(),
        dst_drive_id: String::new(),
        dst_path: dst_root.to_string_lossy().to_string(),
        dst_folder_id: String::new(),
        delete_source: false,
    };
    let out = transfer_items(&fx.harness.coord, &req, false)
        .await
        .expect("transfer_items returns per-item failure for depth cap");
    assert_eq!(out.succeeded, 0);
    assert_eq!(out.failed, 1);
    assert!(
        out.errors.iter().any(|e| e.contains("64")),
        "expected depth limit 64 error, got: {:?}",
        out.errors
    );

    fx.harness.coord.shutdown_log_writer().await;
}

#[tokio::test]
async fn test_notify_refresh_paths_rclone_and_emby() {
    let fx = BridgeFixture::new().await;
    fx.seed_writable_drive("drv_n", "acc_n").await;

    let mut cfg = fx.harness.db.load_config().unwrap();
    cfg.rclone_targets
        .push(make_rclone_target("rc-n", &fx.harness.mock.base_url));
    cfg.emby_servers.push(make_emby_server(
        "emby-n",
        &fx.harness.mock.base_url,
        "emby-key",
    ));
    fx.harness.db.save_config(&cfg).await.unwrap();

    // Local medium notify
    let local_out = notify_refresh_paths(
        &fx.harness.coord,
        &FmNotifyRefreshReq {
            medium: "local".into(),
            drive_id: String::new(),
            paths: vec!["/media/movies/Inception".into()],
            refresh_rclone: true,
            refresh_emby: true,
        },
    )
    .await
    .expect("local notify_refresh_paths must succeed");
    assert!(local_out.succeeded >= 2);
    assert_eq!(local_out.failed, 0);

    // Gdrive medium notify prefixes drive name and emits Emby mapping note
    let cloud_out = notify_refresh_paths(
        &fx.harness.coord,
        &FmNotifyRefreshReq {
            medium: "gdrive".into(),
            drive_id: "drv_n".into(),
            paths: vec!["/Movies/Matrix".into()],
            refresh_rclone: true,
            refresh_emby: true,
        },
    )
    .await
    .expect("cloud notify_refresh_paths must succeed");
    assert!(cloud_out.succeeded >= 2);
    assert!(cloud_out
        .messages
        .iter()
        .any(|m| m.contains("云端路径直接通知 Emby")));
    assert!(fx.harness.mock.count_requests("/vfs/refresh") >= 2);
    assert!(
        fx.harness
            .mock
            .count_requests("/emby/Library/Media/Updated")
            >= 2
    );

    fx.harness.coord.shutdown_log_writer().await;
}

#[cfg(unix)]
#[tokio::test]
async fn test_confined_symlink_rename_move_delete_and_upload_move() {
    use std::os::unix::fs::symlink;
    use strmflow::filemanager::{
        delete_items, is_access_denied_error, FmBatchRenamePreviewRow, FmDeleteReq,
    };

    let fx = BridgeFixture::new().await;
    fx.seed_writable_drive("drv_sym", "acc_sym").await;
    fx.upsert_node(make_cloud_node(
        "fld_sym", "drv_sym", "drv_sym", "SymDst", true, 0,
    ))
    .await;

    let sub_dir = fx.media_root.join("links");
    let dst_dir = fx.media_root.join("moved");
    std::fs::create_dir_all(&sub_dir).unwrap();
    std::fs::create_dir_all(&dst_dir).unwrap();

    let target_file = fx.media_root.join("real_target.nfo");
    std::fs::write(&target_file, b"SENTINEL_TARGET_CONTENT").unwrap();

    // Confined symlink single rename acts only on the symlink entry
    let link_rename = sub_dir.join("alias_a.nfo");
    symlink(&target_file, &link_rename).unwrap();
    rename_item(
        &fx.harness.coord,
        &FmRenameReq {
            medium: "local".into(),
            drive_id: String::new(),
            item_id: link_rename.to_string_lossy().to_string(),
            new_name: "alias_b.nfo".into(),
        },
    )
    .await
    .expect("renaming confined symlink must succeed");
    let renamed_link = sub_dir.join("alias_b.nfo");
    assert!(std::fs::symlink_metadata(&link_rename).is_err());
    assert!(std::fs::symlink_metadata(&renamed_link)
        .unwrap()
        .file_type()
        .is_symlink());
    assert_eq!(
        std::fs::read(&target_file).unwrap(),
        b"SENTINEL_TARGET_CONTENT",
        "single rename must leave underlying target untouched"
    );

    // Confined symlink batch rename acts only on the symlink entry
    let batch_out = execute_batch_rename(
        &fx.harness.coord,
        &FmBatchRenameExecuteReq {
            medium: "local".into(),
            drive_id: String::new(),
            items: vec![FmBatchRenamePreviewRow {
                id: renamed_link.to_string_lossy().to_string(),
                old_name: "alias_b.nfo".into(),
                new_name: "alias_c.nfo".into(),
                changed: true,
                conflict: None,
            }],
        },
    )
    .await
    .expect("batch renaming confined symlink must succeed");
    assert_eq!(batch_out.succeeded, 1, "errors: {:?}", batch_out.errors);
    let batch_renamed_link = sub_dir.join("alias_c.nfo");
    assert!(std::fs::symlink_metadata(&batch_renamed_link)
        .unwrap()
        .file_type()
        .is_symlink());
    assert_eq!(
        std::fs::read(&target_file).unwrap(),
        b"SENTINEL_TARGET_CONTENT",
        "batch rename must leave underlying target untouched"
    );

    // Confined symlink local move moves only the symlink entry
    let move_out = transfer_items(
        &fx.harness.coord,
        &FmTransferReq {
            src_medium: "local".into(),
            src_drive_id: String::new(),
            item_ids: vec![batch_renamed_link.to_string_lossy().to_string()],
            dst_medium: "local".into(),
            dst_drive_id: String::new(),
            dst_path: dst_dir.to_string_lossy().to_string(),
            dst_folder_id: String::new(),
            delete_source: true,
        },
        true,
    )
    .await
    .expect("moving confined symlink must succeed");
    assert_eq!(move_out.succeeded, 1, "errors: {:?}", move_out.errors);
    let moved_link = dst_dir.join("alias_c.nfo");
    assert!(std::fs::symlink_metadata(&batch_renamed_link).is_err());
    assert!(std::fs::symlink_metadata(&moved_link)
        .unwrap()
        .file_type()
        .is_symlink());
    assert_eq!(
        std::fs::read(&target_file).unwrap(),
        b"SENTINEL_TARGET_CONTENT",
        "local move must leave underlying target untouched"
    );

    // Confined symlink upload-move uploads target content under link name and unlinks only symlink
    let up_out = transfer_items(
        &fx.harness.coord,
        &FmTransferReq {
            src_medium: "local".into(),
            src_drive_id: String::new(),
            item_ids: vec![moved_link.to_string_lossy().to_string()],
            dst_medium: "gdrive".into(),
            dst_drive_id: "drv_sym".into(),
            dst_path: String::new(),
            dst_folder_id: "fld_sym".into(),
            delete_source: true,
        },
        true,
    )
    .await
    .expect("upload-moving confined symlink must succeed");
    assert_eq!(up_out.succeeded, 1, "errors: {:?}", up_out.errors);
    assert!(
        std::fs::symlink_metadata(&moved_link).is_err(),
        "upload-move must remove symlink entry"
    );
    assert_eq!(
        std::fs::read(&target_file).unwrap(),
        b"SENTINEL_TARGET_CONTENT",
        "upload-move must leave underlying target untouched"
    );
    let uploaded = fx
        .harness
        .db
        .get_node("uploaded_1")
        .await
        .unwrap()
        .expect("uploaded node must exist");
    assert_eq!(uploaded.name, "alias_c.nfo");
    assert_eq!(
        fx.harness.mock.uploaded_media("uploaded_1").as_deref(),
        Some(b"SENTINEL_TARGET_CONTENT".as_slice())
    );

    // Confined symlink delete removes only symlink entry
    let del_link = sub_dir.join("alias_del.nfo");
    symlink(&target_file, &del_link).unwrap();
    let del_out = delete_items(
        &fx.harness.coord,
        &FmDeleteReq {
            medium: "local".into(),
            drive_id: String::new(),
            item_ids: vec![del_link.to_string_lossy().to_string()],
        },
    )
    .await
    .expect("deleting confined symlink must succeed");
    assert_eq!(del_out.succeeded, 1);
    assert!(std::fs::symlink_metadata(&del_link).is_err());
    assert_eq!(
        std::fs::read(&target_file).unwrap(),
        b"SENTINEL_TARGET_CONTENT"
    );

    // Escaping and dangling symlinks must be rejected with ACCESS_DENIED_PREFIX
    let outside_dir = TempDir::new().expect("create outside temp dir");
    let outside_file = outside_dir.path().join("secret.txt");
    std::fs::write(&outside_file, "OUTSIDE_SECRET").unwrap();
    let escape_link = sub_dir.join("escape.txt");
    symlink(&outside_file, &escape_link).unwrap();
    let dangling_link = sub_dir.join("dangling.txt");
    symlink(fx.media_root.join("missing_target.txt"), &dangling_link).unwrap();

    for bad_link in [&escape_link, &dangling_link] {
        let bad_s = bad_link.to_string_lossy().to_string();

        let err_ren = rename_item(
            &fx.harness.coord,
            &FmRenameReq {
                medium: "local".into(),
                drive_id: String::new(),
                item_id: bad_s.clone(),
                new_name: "hijacked.txt".into(),
            },
        )
        .await
        .expect_err("bad symlink rename must fail");
        assert!(
            is_access_denied_error(&err_ren.to_string()),
            "rename error must carry ACCESS_DENIED_PREFIX: {}",
            err_ren
        );

        let err_move = transfer_items(
            &fx.harness.coord,
            &FmTransferReq {
                src_medium: "local".into(),
                src_drive_id: String::new(),
                item_ids: vec![bad_s.clone()],
                dst_medium: "local".into(),
                dst_drive_id: String::new(),
                dst_path: dst_dir.to_string_lossy().to_string(),
                dst_folder_id: String::new(),
                delete_source: true,
            },
            true,
        )
        .await
        .expect_err("bad symlink local move must fail");
        assert!(
            is_access_denied_error(&err_move.to_string()),
            "move error must carry ACCESS_DENIED_PREFIX: {}",
            err_move
        );

        let err_up = transfer_items(
            &fx.harness.coord,
            &FmTransferReq {
                src_medium: "local".into(),
                src_drive_id: String::new(),
                item_ids: vec![bad_s.clone()],
                dst_medium: "gdrive".into(),
                dst_drive_id: "drv_sym".into(),
                dst_path: String::new(),
                dst_folder_id: "fld_sym".into(),
                delete_source: true,
            },
            true,
        )
        .await
        .expect_err("bad symlink upload-move must fail");
        assert!(
            is_access_denied_error(&err_up.to_string()),
            "upload-move error must carry ACCESS_DENIED_PREFIX: {}",
            err_up
        );

        let err_del = delete_items(
            &fx.harness.coord,
            &FmDeleteReq {
                medium: "local".into(),
                drive_id: String::new(),
                item_ids: vec![bad_s],
            },
        )
        .await
        .expect_err("bad symlink delete must fail");
        assert!(
            is_access_denied_error(&err_del.to_string()),
            "delete error must carry ACCESS_DENIED_PREFIX: {}",
            err_del
        );
    }

    assert_eq!(
        std::fs::read_to_string(&outside_file).unwrap(),
        "OUTSIDE_SECRET",
        "outside target must remain completely untouched"
    );

    fx.harness.coord.shutdown_log_writer().await;
}

#[cfg(unix)]
#[tokio::test]
async fn test_relative_symlink_cross_directory_move_security_and_sibling_rename_collisions() {
    use std::os::unix::fs::symlink;
    use strmflow::filemanager::{is_access_denied_error, FmBatchRenamePreviewRow};

    let fx = BridgeFixture::new().await;

    // Relative symlink that is confined at source but escapes allowed_roots when moved shallower
    let sub_dir = fx.media_root.join("sub");
    let deep_dir = sub_dir.join("deep");
    let peer_dir = sub_dir.join("peer");
    let other_dir = fx.media_root.join("other");
    std::fs::create_dir_all(&deep_dir).unwrap();
    std::fs::create_dir_all(&peer_dir).unwrap();
    std::fs::create_dir_all(&other_dir).unwrap();

    // Target inside allowed_roots at sub/target.txt and an outside file at <temp>/target.txt
    let inside_target = sub_dir.join("target.txt");
    std::fs::write(&inside_target, "INSIDE_TARGET").unwrap();
    let outside_target = fx
        .media_root
        .parent()
        .expect("media_root has parent temp dir")
        .join("target.txt");
    std::fs::write(&outside_target, "OUTSIDE_TARGET").unwrap();

    let rel_link = deep_dir.join("rel_link.txt");
    symlink("../target.txt", &rel_link).unwrap();

    // Moving deep/rel_link.txt (-> ../target.txt) to media_root would resolve to <temp>/target.txt
    let err_escape = transfer_items(
        &fx.harness.coord,
        &FmTransferReq {
            src_medium: "local".into(),
            src_drive_id: String::new(),
            item_ids: vec![rel_link.to_string_lossy().to_string()],
            dst_medium: "local".into(),
            dst_drive_id: String::new(),
            dst_path: fx.media_root.to_string_lossy().to_string(),
            dst_folder_id: String::new(),
            delete_source: true,
        },
        true,
    )
    .await
    .expect_err("moving relative symlink so it escapes allowed_roots must fail");
    assert!(
        is_access_denied_error(&err_escape.to_string()),
        "escape error must carry ACCESS_DENIED_PREFIX: {}",
        err_escape
    );
    assert!(
        std::fs::symlink_metadata(&rel_link).is_ok(),
        "rejected move must leave source relative symlink intact"
    );
    assert!(
        std::fs::symlink_metadata(fx.media_root.join("rel_link.txt")).is_err(),
        "rejected move must not create destination symlink"
    );

    // Moving deep/rel_link.txt to other/sub_other would dangle (other/target.txt does not exist)
    let other_deep = other_dir.join("deep");
    std::fs::create_dir_all(&other_deep).unwrap();
    let err_dangling = transfer_items(
        &fx.harness.coord,
        &FmTransferReq {
            src_medium: "local".into(),
            src_drive_id: String::new(),
            item_ids: vec![rel_link.to_string_lossy().to_string()],
            dst_medium: "local".into(),
            dst_drive_id: String::new(),
            dst_path: other_deep.to_string_lossy().to_string(),
            dst_folder_id: String::new(),
            delete_source: true,
        },
        true,
    )
    .await
    .expect_err("moving relative symlink so it becomes dangling must fail");
    assert!(
        is_access_denied_error(&err_dangling.to_string()),
        "dangling rebase error must carry ACCESS_DENIED_PREFIX: {}",
        err_dangling
    );

    // Moving deep/rel_link.txt to sub/peer still resolves ../target.txt -> sub/target.txt (confined)
    let ok_move = transfer_items(
        &fx.harness.coord,
        &FmTransferReq {
            src_medium: "local".into(),
            src_drive_id: String::new(),
            item_ids: vec![rel_link.to_string_lossy().to_string()],
            dst_medium: "local".into(),
            dst_drive_id: String::new(),
            dst_path: peer_dir.to_string_lossy().to_string(),
            dst_folder_id: String::new(),
            delete_source: true,
        },
        true,
    )
    .await
    .expect("moving relative symlink whose rebased target remains confined must succeed");
    assert_eq!(ok_move.succeeded, 1, "errors: {:?}", ok_move.errors);
    let moved_rel = peer_dir.join("rel_link.txt");
    assert!(std::fs::symlink_metadata(&moved_rel)
        .unwrap()
        .file_type()
        .is_symlink());
    assert_eq!(
        std::fs::read_to_string(&moved_rel).unwrap(),
        "INSIDE_TARGET"
    );

    // Cyclic symlink batch rename: a.nfo -> b.nfo, b.nfo -> c.nfo where targets live elsewhere
    let targets_dir = fx.media_root.join("targets");
    let cyclic_dir = fx.media_root.join("cyclic");
    std::fs::create_dir_all(&targets_dir).unwrap();
    std::fs::create_dir_all(&cyclic_dir).unwrap();

    let t1 = targets_dir.join("t1.nfo");
    let t2 = targets_dir.join("t2.nfo");
    std::fs::write(&t1, "TARGET_ONE").unwrap();
    std::fs::write(&t2, "TARGET_TWO").unwrap();

    let link_a = cyclic_dir.join("a.nfo");
    let link_b = cyclic_dir.join("b.nfo");
    let link_c = cyclic_dir.join("c.nfo");
    symlink(&t1, &link_a).unwrap();
    symlink(&t2, &link_b).unwrap();

    let cyclic_out = execute_batch_rename(
        &fx.harness.coord,
        &FmBatchRenameExecuteReq {
            medium: "local".into(),
            drive_id: String::new(),
            items: vec![
                FmBatchRenamePreviewRow {
                    id: link_a.to_string_lossy().to_string(),
                    old_name: "a.nfo".into(),
                    new_name: "b.nfo".into(),
                    changed: true,
                    conflict: None,
                },
                FmBatchRenamePreviewRow {
                    id: link_b.to_string_lossy().to_string(),
                    old_name: "b.nfo".into(),
                    new_name: "c.nfo".into(),
                    changed: true,
                    conflict: None,
                },
            ],
        },
    )
    .await
    .expect("cyclic symlink batch rename must succeed");
    assert_eq!(cyclic_out.succeeded, 2, "errors: {:?}", cyclic_out.errors);
    assert_eq!(cyclic_out.failed, 0);
    assert!(std::fs::symlink_metadata(&link_a).is_err());
    assert!(std::fs::symlink_metadata(&link_b)
        .unwrap()
        .file_type()
        .is_symlink());
    assert!(std::fs::symlink_metadata(&link_c)
        .unwrap()
        .file_type()
        .is_symlink());
    assert_eq!(std::fs::read_to_string(&link_b).unwrap(), "TARGET_ONE");
    assert_eq!(std::fs::read_to_string(&link_c).unwrap(), "TARGET_TWO");
    assert_eq!(std::fs::read_to_string(&t1).unwrap(), "TARGET_ONE");
    assert_eq!(std::fs::read_to_string(&t2).unwrap(), "TARGET_TWO");

    // Single rename onto a sibling symlink pointing back to src must fail with collision error
    let collide_dir = fx.media_root.join("collide");
    std::fs::create_dir_all(&collide_dir).unwrap();
    let real_file = collide_dir.join("target.nfo");
    std::fs::write(&real_file, "REAL_CONTENT").unwrap();
    let sibling_alias = collide_dir.join("alias.nfo");
    symlink(&real_file, &sibling_alias).unwrap();

    let err_collide = rename_item(
        &fx.harness.coord,
        &FmRenameReq {
            medium: "local".into(),
            drive_id: String::new(),
            item_id: real_file.to_string_lossy().to_string(),
            new_name: "alias.nfo".into(),
        },
    )
    .await
    .expect_err("renaming target.nfo onto sibling symlink alias.nfo must fail");
    assert!(
        err_collide.to_string().contains("已存在"),
        "expected collision error, got: {}",
        err_collide
    );
    assert!(std::fs::symlink_metadata(&real_file).is_ok());
    assert!(std::fs::symlink_metadata(&sibling_alias)
        .unwrap()
        .file_type()
        .is_symlink());

    fx.harness.coord.shutdown_log_writer().await;
}

#[tokio::test]
async fn test_cloud_delete_and_rename_sync_local_strm_immediately() {
    use strmflow::filemanager::{delete_items, FmDeleteReq};

    let fx = BridgeFixture::new().await;
    fx.seed_writable_drive_with_token("drv_strm_fm", "acc_strm_fm", "tok_1")
        .await;
    let drive_name = fx
        .harness
        .db
        .get_drive("drv_strm_fm")
        .await
        .unwrap()
        .unwrap()
        .drive_name;
    fx.upsert_node(make_cloud_node(
        "fld_movies",
        "drv_strm_fm",
        "drv_strm_fm",
        "Movies",
        true,
        0,
    ))
    .await;
    fx.upsert_node(make_cloud_node(
        "vid_1",
        "drv_strm_fm",
        "fld_movies",
        "ep01.mkv",
        false,
        1024,
    ))
    .await;

    let task = fx
        .harness
        .seed_task(
            "task-fm-strm",
            "drv_strm_fm",
            &format!("/{}/Movies", drive_name),
        )
        .await;

    let strm_root = std::path::PathBuf::from(&task.strm_output_dir);
    std::fs::create_dir_all(&strm_root).unwrap();
    let old_strm = strm_root.join("ep01.strm");
    std::fs::write(&old_strm, "/mnt/Movies/ep01.mkv").unwrap();

    fx.harness
        .mock
        .push_changes(common::MockResponse::ok(serde_json::json!({
            "changes": [{
                "fileId": "vid_1",
                "removed": false,
                "file": {
                    "id": "vid_1",
                    "name": "ep01_v2.mkv",
                    "mimeType": "video/x-matroska",
                    "parents": ["fld_movies"],
                    "size": "1024",
                    "md5Checksum": "",
                    "modifiedTime": "2026-01-01T00:00:00Z",
                    "trashed": false,
                    "driveId": "drv_strm_fm"
                }
            }],
            "newStartPageToken": "tok_2"
        })));

    // Rename cloud video -> old .strm removed, new .strm created immediately via catchup
    rename_item(
        &fx.harness.coord,
        &FmRenameReq {
            medium: "gdrive".into(),
            drive_id: "drv_strm_fm".into(),
            item_id: "vid_1".into(),
            new_name: "ep01_v2.mkv".into(),
        },
    )
    .await
    .expect("cloud rename must succeed");

    let new_strm = strm_root.join("ep01_v2.strm");
    assert!(
        !old_strm.exists(),
        "old .strm should be deleted immediately after cloud rename"
    );
    assert!(
        new_strm.exists(),
        "new .strm should be created immediately after cloud rename"
    );

    fx.harness
        .mock
        .push_changes(common::MockResponse::ok(serde_json::json!({
            "changes": [{
                "fileId": "vid_1",
                "removed": false,
                "file": {
                    "id": "vid_1",
                    "name": "ep01_v2.mkv",
                    "mimeType": "video/x-matroska",
                    "parents": ["fld_movies"],
                    "size": "1024",
                    "md5Checksum": "",
                    "modifiedTime": "2026-01-01T00:00:00Z",
                    "trashed": true,
                    "driveId": "drv_strm_fm"
                }
            }],
            "newStartPageToken": "tok_3"
        })));

    // Delete cloud video -> corresponding .strm deleted immediately via catchup
    let del_res = delete_items(
        &fx.harness.coord,
        &FmDeleteReq {
            medium: "gdrive".into(),
            drive_id: "drv_strm_fm".into(),
            item_ids: vec!["vid_1".into()],
        },
    )
    .await
    .expect("cloud delete must succeed");
    assert_eq!(del_res.succeeded, 1);
    assert_eq!(del_res.failed, 0);
    assert!(
        !new_strm.exists(),
        "corresponding .strm should be deleted immediately after cloud delete"
    );

    fx.harness.coord.shutdown_log_writer().await;
}

#[tokio::test]
async fn test_transfer_cloud_to_local_folder_child_errors_surface_failed_and_exclude_folder_success(
) {
    let fx = BridgeFixture::new().await;
    fx.seed_writable_drive("drv_dl_err", "acc_dl_err").await;

    fx.upsert_node(make_cloud_node(
        "file_ok",
        "drv_dl_err",
        "drv_dl_err",
        "standalone.nfo",
        false,
        8,
    ))
    .await;
    fx.harness
        .mock
        .set_file_media("file_ok", StatusCode::OK, b"OK_ALONE".to_vec());

    fx.upsert_node(make_cloud_node(
        "fld_healthy",
        "drv_dl_err",
        "drv_dl_err",
        "HealthyFolder",
        true,
        0,
    ))
    .await;
    fx.upsert_node(make_cloud_node(
        "healthy_1",
        "drv_dl_err",
        "fld_healthy",
        "good_a.nfo",
        false,
        6,
    ))
    .await;
    fx.harness
        .mock
        .set_file_media("healthy_1", StatusCode::OK, b"GOOD_A".to_vec());

    fx.upsert_node(make_cloud_node(
        "fld_partial",
        "drv_dl_err",
        "drv_dl_err",
        "PartialFolder",
        true,
        0,
    ))
    .await;
    fx.upsert_node(make_cloud_node(
        "partial_ok",
        "drv_dl_err",
        "fld_partial",
        "child_ok.nfo",
        false,
        7,
    ))
    .await;
    fx.harness
        .mock
        .set_file_media("partial_ok", StatusCode::OK, b"CHILD_1".to_vec());
    fx.upsert_node(make_cloud_node(
        "partial_fail_1",
        "drv_dl_err",
        "fld_partial",
        "child_fail_1.nfo",
        false,
        10,
    ))
    .await;
    fx.harness.mock.set_file_media(
        "partial_fail_1",
        StatusCode::INTERNAL_SERVER_ERROR,
        b"upstream error 1".to_vec(),
    );
    fx.upsert_node(make_cloud_node(
        "partial_fail_2",
        "drv_dl_err",
        "fld_partial",
        "child_fail_2.nfo",
        false,
        10,
    ))
    .await;
    fx.harness.mock.set_file_media(
        "partial_fail_2",
        StatusCode::INTERNAL_SERVER_ERROR,
        b"upstream error 2".to_vec(),
    );

    let dst_dir = fx.media_root.join("dl_partial_out");
    std::fs::create_dir_all(&dst_dir).unwrap();
    let req = FmTransferReq {
        src_medium: "gdrive".into(),
        src_drive_id: "drv_dl_err".into(),
        item_ids: vec!["file_ok".into(), "fld_healthy".into(), "fld_partial".into()],
        dst_medium: "local".into(),
        dst_drive_id: String::new(),
        dst_path: dst_dir.to_string_lossy().to_string(),
        dst_folder_id: String::new(),
        delete_source: false,
    };

    let out = transfer_items(&fx.harness.coord, &req, false)
        .await
        .expect("transfer_items must return structured FmOpResult");

    assert_eq!(
        out.failed, 2,
        "each failed child file must increment out.failed; errors: {:?}",
        out.errors
    );
    assert_eq!(
        out.succeeded, 2,
        "only standalone file and healthy folder should count as succeeded; messages: {:?}",
        out.messages
    );
    assert!(
        out.errors.iter().any(|e| e.contains("child_fail_1.nfo")),
        "expected error for child_fail_1.nfo, got {:?}",
        out.errors
    );
    assert!(
        out.errors.iter().any(|e| e.contains("child_fail_2.nfo")),
        "expected error for child_fail_2.nfo, got {:?}",
        out.errors
    );
    assert!(
        !out.messages.iter().any(|m| m.contains("PartialFolder")),
        "folder with failed children must not report success in messages: {:?}",
        out.messages
    );
    assert_eq!(
        std::fs::read_to_string(dst_dir.join("HealthyFolder/good_a.nfo")).unwrap(),
        "GOOD_A"
    );

    fx.harness.coord.shutdown_log_writer().await;
}

#[tokio::test]
async fn test_stream_prepared_archive_cloud_truncation_aborts_without_footer() {
    use flate2::read::GzDecoder;
    use std::io::Read;
    use strmflow::filemanager::{
        prepare_archive_plan, stream_prepared_archive, FmDownloadArchiveReq,
    };

    let fx = BridgeFixture::new().await;
    fx.seed_writable_drive("drv_arch", "acc_arch").await;

    fx.upsert_node(make_cloud_node(
        "cloud_short",
        "drv_arch",
        "drv_arch",
        "short.txt",
        false,
        4096,
    ))
    .await;
    fx.harness
        .mock
        .set_file_media_stream("cloud_short", StatusCode::OK, 300, true);

    fx.upsert_node(make_cloud_node(
        "cloud_drop",
        "drv_arch",
        "drv_arch",
        "drop.txt",
        false,
        4096,
    ))
    .await;
    fx.harness
        .mock
        .set_file_media_mid_stream_error("cloud_drop", vec![0x42; 300]);

    for item_id in ["cloud_short", "cloud_drop"] {
        for (format, range_hdr) in [
            ("zip", None),
            ("zip_store", None),
            ("tar", None),
            ("tar", Some("bytes=0-2047")),
            ("tar_gz", None),
        ] {
            let plan = prepare_archive_plan(
                &fx.harness.coord,
                &FmDownloadArchiveReq {
                    medium: "gdrive".into(),
                    drive_id: "drv_arch".into(),
                    item_ids: vec![item_id.into()],
                    archive_name: Some("fault-test".into()),
                    format: format.into(),
                },
            )
            .await
            .expect("prepare_archive_plan should succeed");

            let dl = stream_prepared_archive(
                fx.harness.coord.clone(),
                std::sync::Arc::new(plan),
                range_hdr,
                false,
                None,
            )
            .expect("archive stream should spawn");
            let mut body_stream = dl.body.into_data_stream();
            let mut emitted = Vec::new();
            let mut saw_err = false;
            while let Some(chunk_res) = body_stream.next().await {
                match chunk_res {
                    Ok(chunk) => emitted.extend_from_slice(&chunk),
                    Err(_) => {
                        saw_err = true;
                        break;
                    }
                }
            }

            assert!(
                saw_err,
                "item={} format={} range={:?} must abort HTTP body stream on upstream truncation",
                item_id, format, range_hdr
            );
            match format {
                "zip" | "zip_store" => {
                    assert!(
                        !emitted
                            .windows(4)
                            .any(|w| w == 0x0605_4b50u32.to_le_bytes()),
                        "item={} format={} must not emit ZIP EOCD",
                        item_id,
                        format
                    );
                    assert!(
                        !emitted
                            .windows(4)
                            .any(|w| w == 0x0201_4b50u32.to_le_bytes()),
                        "item={} format={} must not emit ZIP Central Directory",
                        item_id,
                        format
                    );
                }
                "tar" => {
                    if let Some(expected_len) = dl.content_length {
                        assert!(
                            (emitted.len() as u64) < expected_len,
                            "item={} format=tar range={:?} must abort before emitting full length",
                            item_id,
                            range_hdr
                        );
                    }
                }
                "tar_gz" => {
                    let mut dec = GzDecoder::new(&emitted[..]);
                    let mut raw_tar = Vec::new();
                    assert!(
                        dec.read_to_end(&mut raw_tar).is_err(),
                        "item={} format=tar_gz must not emit a valid Gzip trailer",
                        item_id
                    );
                }
                _ => unreachable!(),
            }
        }
    }

    fx.harness.coord.shutdown_log_writer().await;
}

#[tokio::test]
async fn test_read_only_account_blocks_cloud_mutations_and_archive_invalid_inputs() {
    use strmflow::filemanager::{prepare_archive_plan, FmDownloadArchiveReq};

    let fx = BridgeFixture::new().await;
    // seed_account defaults read_only_lock = true; verify cloud mutations fail closed before HTTP.
    fx.harness.seed_account("acc_ro").await;
    fx.harness.seed_drive("drv_ro", "acc_ro", "tok_ro").await;
    fx.upsert_node(make_cloud_node(
        "cloud_ro_file",
        "drv_ro",
        "drv_ro",
        "Protected.mkv",
        false,
        2048,
    ))
    .await;

    let rename_res = rename_item(
        &fx.harness.coord,
        &FmRenameReq {
            medium: "gdrive".into(),
            drive_id: "drv_ro".into(),
            item_id: "cloud_ro_file".into(),
            new_name: "Tampered.mkv".into(),
        },
    )
    .await;
    assert!(
        rename_res.is_err(),
        "cloud rename on read_only_lock account must be rejected"
    );
    assert!(
        fx.harness.mock.patch_requests().is_empty(),
        "read_only_lock rejection must happen before any PATCH request is sent"
    );

    // Invalid archive preparation inputs must fail cleanly with errors.
    let empty_items = prepare_archive_plan(
        &fx.harness.coord,
        &FmDownloadArchiveReq {
            medium: "local".into(),
            drive_id: String::new(),
            item_ids: Vec::new(),
            archive_name: Some("empty".into()),
            format: "zip".into(),
        },
    )
    .await;
    assert!(empty_items.is_err(), "empty item_ids must be rejected");

    let local_file = fx.media_root.join("ok.txt");
    std::fs::write(&local_file, b"hello").unwrap();
    let bad_format = prepare_archive_plan(
        &fx.harness.coord,
        &FmDownloadArchiveReq {
            medium: "local".into(),
            drive_id: String::new(),
            item_ids: vec![local_file.to_string_lossy().to_string()],
            archive_name: Some("badfmt".into()),
            format: "rar".into(),
        },
    )
    .await;
    assert!(
        bad_format.is_err(),
        "unsupported archive format must be rejected"
    );

    let outside_dir = TempDir::new().expect("create outside dir");
    let outside_file = outside_dir.path().join("outside.txt");
    std::fs::write(&outside_file, b"secret").unwrap();
    let outside_plan = prepare_archive_plan(
        &fx.harness.coord,
        &FmDownloadArchiveReq {
            medium: "local".into(),
            drive_id: String::new(),
            item_ids: vec![outside_file.to_string_lossy().to_string()],
            archive_name: Some("escape".into()),
            format: "zip".into(),
        },
    )
    .await;
    assert!(
        outside_plan.is_err(),
        "archive plan targeting path outside allowed roots must be rejected"
    );

    fx.harness.coord.shutdown_log_writer().await;
}
