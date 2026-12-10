use super::super::*;
use super::*;
use crate::db::Database;
use crate::models::*;

#[tokio::test]
async fn test_describe_drive_carrier_masks_account_email() {
    let tmp = std::env::temp_dir().join(format!(
        "strmflow_fm_mask_email_{}",
        uuid::Uuid::new_v4().simple()
    ));
    std::fs::create_dir_all(&tmp).unwrap();
    let db = Database::open(&tmp.join("test.db")).unwrap();
    let gdrive = crate::gdrive::GoogleDriveHub::new("", 4.0).unwrap();
    let dispatcher = crate::integrations::IntegrationDispatcher::new().unwrap();
    let coord = SyncCoordinator::new(db, gdrive, dispatcher);

    let drive = DriveRecord {
        drive_id: "drv-email-1".into(),
        account_id: "acc-1".into(),
        watch_account_id: String::new(),
        pool_id: String::new(),
        pull_concurrency_mode: "auto".into(),
        pull_concurrency: 0,
        pull_stream_cap: 0,
        pull_calibrated_at: None,
        drive_name: "Media Drive".into(),
        remark: String::new(),
        is_team_drive: true,
        start_page_token: String::new(),
        last_full_sync_at: None,
        last_inc_sync_at: None,
        watch_channel_id: String::new(),
        watch_resource_id: String::new(),
        watch_expiration: None,
        total_nodes: 0,
    };
    let acc = GoogleAccount {
        id: "acc-1".into(),
        name: "Primary".into(),
        email: "alice.example99@gmail.com".into(),
        auth_type: GoogleAuthType::OAuth,
        client_id: "cid".into(),
        client_secret: "csec".into(),
        refresh_token: "rtok".into(),
        sa_private_key: String::new(),
        sa_project_id: String::new(),
        sa_token_uri: String::new(),
        qps_limit: None,
        enabled: true,
        read_only_lock: true,
        oauth_scopes: String::new(),
        created_at: chrono::Utc::now(),
    };

    let meta = describe_drive_carrier(&coord, &drive, Some(&acc)).await;
    assert_eq!(meta.account_email, "ali***99@gmail.com");
    assert!(!meta.account_email.contains("alice.example99"));

    let unbound = describe_drive_carrier(&coord, &drive, None).await;
    assert!(unbound.account_email.is_empty());

    let _ = std::fs::remove_dir_all(&tmp);
}

#[tokio::test]
async fn storage_media_reports_exists_and_init_local_root_creates_missing_root() {
    let tmp = tempfile::tempdir().unwrap();
    let data_dir = tmp.path().join("data");
    let missing_root = tmp.path().join("fresh_strm_output");
    std::fs::create_dir_all(&data_dir).unwrap();

    let db = crate::db::Database::open(&data_dir.join("strmflow.db")).unwrap();
    let mut cfg = db.load_config().unwrap();
    cfg.strm_defaults.default_strm_output_root = missing_root.to_string_lossy().to_string();
    db.save_config(&cfg).await.unwrap();

    let gdrive = crate::gdrive::GoogleDriveHub::new("", 4.0).unwrap();
    let dispatcher = crate::integrations::IntegrationDispatcher::new().unwrap();
    let coord = SyncCoordinator::new(db, gdrive, dispatcher);
    let media = list_storage_media(&coord).await.unwrap();
    let default_strm = media
        .iter()
        .find(|m| m.id == "default-strm")
        .expect("default-strm medium should exist in list");
    assert!(
        !default_strm.exists,
        "missing default STRM root must report exists = false"
    );

    let created = init_local_root(&coord, &default_strm.root_path)
        .await
        .unwrap();
    assert!(!created.is_empty());
    assert!(missing_root.exists() && missing_root.is_dir());

    let media_after = list_storage_media(&coord).await.unwrap();
    let default_strm_after = media_after
        .iter()
        .find(|m| m.id == "default-strm")
        .expect("default-strm medium should exist after init");
    assert!(
        default_strm_after.exists,
        "initialized default STRM root must report exists = true"
    );

    // Unconfigured paths must be rejected
    let unconfigured = tmp.path().join("unconfigured_dir");
    let err = init_local_root(&coord, &unconfigured.to_string_lossy())
        .await
        .unwrap_err();
    assert!(err.to_string().contains(ACCESS_DENIED_PREFIX));
    assert!(!unconfigured.exists());
}

#[tokio::test]
async fn test_preview_file_bounds_oversized_local_text_and_sets_editable() {
    const MAX_TEXT_BYTES: usize = 2 * 1024 * 1024;
    let tmp = tempfile::tempdir().unwrap();
    let data_dir = tmp.path().join("data");
    let root_dir = tmp.path().join("media");
    std::fs::create_dir_all(&data_dir).unwrap();
    std::fs::create_dir_all(&root_dir).unwrap();

    let big_file = root_dir.join("huge.log");
    let mut big_data = vec![b'A'; MAX_TEXT_BYTES];
    big_data.extend_from_slice(&vec![b'B'; 4096]);
    std::fs::write(&big_file, &big_data).unwrap();

    let small_file = root_dir.join("small.txt");
    std::fs::write(&small_file, b"hello strmflow").unwrap();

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

    let big_resp = preview_file(
        &coord,
        &FmPreviewQuery {
            medium: "local".into(),
            drive_id: String::new(),
            item_id: big_file.to_string_lossy().to_string(),
        },
    )
    .await
    .unwrap();
    assert_eq!(big_resp.preview_kind, "text");
    assert_eq!(big_resp.size, big_data.len() as i64);
    assert_eq!(big_resp.content.len(), MAX_TEXT_BYTES);
    assert!(
        !big_resp.editable,
        "oversized text file must not be editable"
    );
    assert!(big_resp.content.bytes().all(|b| b == b'A'));

    let small_resp = preview_file(
        &coord,
        &FmPreviewQuery {
            medium: "local".into(),
            drive_id: String::new(),
            item_id: small_file.to_string_lossy().to_string(),
        },
    )
    .await
    .unwrap();
    assert_eq!(small_resp.preview_kind, "text");
    assert_eq!(small_resp.content, "hello strmflow");
    assert!(small_resp.editable, "small text file must be editable");
}

#[tokio::test]
async fn test_open_raw_stream_local_streaming_and_32mb_limit() {
    let tmp = tempfile::tempdir().unwrap();
    let data_dir = tmp.path().join("data");
    let root_dir = tmp.path().join("media");
    std::fs::create_dir_all(&data_dir).unwrap();
    std::fs::create_dir_all(&root_dir).unwrap();

    // 200 KiB PNG file (> 3x 64 KiB stream chunks)
    let img_path = root_dir.join("poster.png");
    let img_bytes: Vec<u8> = (0..(200 * 1024)).map(|i| (i % 251) as u8).collect();
    std::fs::write(&img_path, &img_bytes).unwrap();

    // Sparse > 32 MB file to verify limit enforcement without allocating 32 MB in RAM
    let huge_path = root_dir.join("oversized.jpg");
    let huge_f = std::fs::File::create(&huge_path).unwrap();
    huge_f.set_len(32 * 1024 * 1024 + 1).unwrap();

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

    let (body, ctype) = open_raw_stream(
        &coord,
        &FmPreviewQuery {
            medium: "local".into(),
            drive_id: String::new(),
            item_id: img_path.to_string_lossy().to_string(),
        },
    )
    .await
    .unwrap();
    assert_eq!(ctype, "image/png");
    let collected = axum::body::to_bytes(body, 1024 * 1024).await.unwrap();
    assert_eq!(collected.as_ref(), img_bytes.as_slice());

    let err = open_raw_stream(
        &coord,
        &FmPreviewQuery {
            medium: "local".into(),
            drive_id: String::new(),
            item_id: huge_path.to_string_lossy().to_string(),
        },
    )
    .await
    .expect_err("files over 32MB must be rejected");
    assert!(err.to_string().contains("32MB"));
}
