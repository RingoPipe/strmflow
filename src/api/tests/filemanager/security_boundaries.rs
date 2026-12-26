use crate::api::test_support::*;
use crate::api::*;
use crate::models::*;
use axum::http::StatusCode;
use chrono::Utc;
use serde_json::json;

#[tokio::test]
async fn test_api_fm_http_security_boundaries_oneshot() {
    use axum::body::Body;
    use axum::http::Request;
    use tower::ServiceExt;

    let tmp = tempfile::tempdir().unwrap();
    let data_dir = tmp.path().join("data");
    let allowed_root = tmp.path().join("library");
    let src_dir = allowed_root.join("src");
    let dst_dir = allowed_root.join("dst");
    let outside_dir = tmp.path().join("outside");
    std::fs::create_dir_all(&data_dir).unwrap();
    std::fs::create_dir_all(&src_dir).unwrap();
    std::fs::create_dir_all(&dst_dir).unwrap();
    std::fs::create_dir_all(&outside_dir).unwrap();

    let src_file = src_dir.join("clip.mkv");
    let dst_existing = dst_dir.join("clip.mkv");
    std::fs::write(&src_file, "SRC_BYTES").unwrap();
    std::fs::write(&dst_existing, "DST_KEEP").unwrap();

    let batch_a = allowed_root.join("batch_a.txt");
    let batch_b = allowed_root.join("batch_b.txt");
    std::fs::write(&batch_a, "ALPHA").unwrap();
    std::fs::write(&batch_b, "BETA").unwrap();

    let outside_secret = outside_dir.join("secret.txt");
    std::fs::write(&outside_secret, "SECRET").unwrap();

    #[cfg(unix)]
    let escaping_link = {
        let p = allowed_root.join("escape.txt");
        std::os::unix::fs::symlink(&outside_secret, &p).unwrap();
        p
    };

    let mut cfg = AppConfig::default();
    cfg.auth.enabled = false;
    cfg.file_manager_roots.push(FileManagerRoot {
        id: "r-lib".into(),
        name: "Library".into(),
        path: allowed_root.to_string_lossy().to_string(),
    });
    let mut state = build_test_api_state(&data_dir, &cfg);
    state.allowed_local_roots = vec![allowed_root.clone()];
    let db = state.coord.db.clone();

    // Seed a read-only locked cloud account & drive, plus a writable destination drive
    db.upsert_account(&GoogleAccount {
        id: "acc-ro".into(),
        name: "Locked".into(),
        email: "locked@example.com".into(),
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
        created_at: Utc::now(),
    })
    .await
    .unwrap();
    db.upsert_account(&GoogleAccount {
        id: "acc-rw".into(),
        name: "Writable".into(),
        email: "rw@example.com".into(),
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
        read_only_lock: false,
        created_at: Utc::now(),
    })
    .await
    .unwrap();
    let drv = DriveRecord {
        drive_id: "drv-ro".into(),
        account_id: "acc-ro".into(),
        watch_account_id: String::new(),
        pool_id: String::new(),
        pull_concurrency_mode: "auto".into(),
        pull_concurrency: 0,
        pull_stream_cap: 0,
        pull_calibrated_at: None,
        drive_name: "LockedMovies".into(),
        remark: String::new(),
        is_team_drive: true,
        start_page_token: "1".into(),
        last_full_sync_at: None,
        last_inc_sync_at: None,
        watch_channel_id: String::new(),
        watch_resource_id: String::new(),
        watch_expiration: None,
        total_nodes: 2,
        provider_type: Default::default(),
        provider_config_json: "{}".to_string(),
    };
    db.upsert_drive(&drv).await.unwrap();
    let mut drv_rw = drv.clone();
    drv_rw.drive_id = "drv-rw".into();
    drv_rw.account_id = "acc-rw".into();
    drv_rw.drive_name = "WritableMovies".into();
    drv_rw.total_nodes = 0;
    db.upsert_drive(&drv_rw).await.unwrap();
    db.replace_drive_tree(
        &drv,
        &[
            CloudNode {
                id: "node-ro-1".into(),
                drive_id: "drv-ro".into(),
                parent_id: "drv-ro".into(),
                name: "movie.nfo".into(),
                mime_type: "text/plain".into(),
                is_dir: false,
                size: 10,
                md5_checksum: String::new(),
                modified_time: 1000,
                shortcut_target_id: String::new(),
                shortcut_target_mime: String::new(),
                trashed: false,
            },
            CloudNode {
                id: "node-trav-dir".into(),
                drive_id: "drv-ro".into(),
                parent_id: "drv-ro".into(),
                name: "..".into(),
                mime_type: "application/vnd.google-apps.folder".into(),
                is_dir: true,
                size: 0,
                md5_checksum: String::new(),
                modified_time: 1000,
                shortcut_target_id: String::new(),
                shortcut_target_mime: String::new(),
                trashed: false,
            },
        ],
    )
    .await
    .unwrap();

    let app = build_router(state);

    let post_json = |uri: &str, payload: serde_json::Value| {
        Request::builder()
            .method("POST")
            .uri(uri)
            .header("content-type", "application/json")
            .body(Body::from(payload.to_string()))
            .unwrap()
    };
    let put_json = |uri: &str, payload: serde_json::Value| {
        Request::builder()
            .method("PUT")
            .uri(uri)
            .header("content-type", "application/json")
            .body(Body::from(payload.to_string()))
            .unwrap()
    };

    // Invalid names rejected (400)
    for bad_name in ["..", ".", "a/b", "a\\b", ""] {
        let r = app
            .clone()
            .oneshot(post_json(
                "/api/fm/mkdir",
                json!({
                    "medium": "local",
                    "parent_path": allowed_root.to_string_lossy(),
                    "name": bad_name
                }),
            ))
            .await
            .unwrap();
        assert_eq!(
            r.status(),
            StatusCode::BAD_REQUEST,
            "mkdir bad name '{}'",
            bad_name
        );

        let r = app
            .clone()
            .oneshot(post_json(
                "/api/fm/rename",
                json!({
                    "medium": "local",
                    "item_id": batch_a.to_string_lossy(),
                    "new_name": bad_name
                }),
            ))
            .await
            .unwrap();
        assert_eq!(
            r.status(),
            StatusCode::BAD_REQUEST,
            "rename bad name '{}'",
            bad_name
        );
    }

    // Protected system paths rejected (403)
    #[cfg(unix)]
    for sys_path in ["/etc", "/etc/passwd", "/tmp/../etc/passwd"] {
        let r = app
            .clone()
            .oneshot(post_json(
                "/api/fm/delete",
                json!({ "medium": "local", "item_ids": [sys_path] }),
            ))
            .await
            .unwrap();
        assert_eq!(
            r.status(),
            StatusCode::FORBIDDEN,
            "delete protected {}",
            sys_path
        );

        let r = app
            .clone()
            .oneshot(put_json(
                "/api/fm/file-content",
                json!({ "medium": "local", "item_id": sys_path, "content": "x" }),
            ))
            .await
            .unwrap();
        assert_eq!(
            r.status(),
            StatusCode::FORBIDDEN,
            "save protected {}",
            sys_path
        );
    }

    // Out-of-root paths & escaping symlinks rejected (403)
    let r_out = app
        .clone()
        .oneshot(
            Request::builder()
                .uri(format!(
                    "/api/fm/raw?medium=local&item_id={}",
                    url::form_urlencoded::byte_serialize(
                        outside_secret.to_string_lossy().as_bytes()
                    )
                    .collect::<String>()
                ))
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(r_out.status(), StatusCode::FORBIDDEN);

    #[cfg(unix)]
    {
        let r_sym = app
            .clone()
            .oneshot(post_json(
                "/api/fm/delete",
                json!({
                    "medium": "local",
                    "item_ids": [escaping_link.to_string_lossy()]
                }),
            ))
            .await
            .unwrap();
        assert_eq!(r_sym.status(), StatusCode::FORBIDDEN);
        assert!(outside_secret.exists());
    }

    // Local copy & move collision protection (no silent overwrite)
    for uri in ["/api/fm/copy", "/api/fm/move"] {
        let r = app
            .clone()
            .oneshot(post_json(
                uri,
                json!({
                    "src_medium": "local",
                    "item_ids": [src_file.to_string_lossy()],
                    "dst_medium": "local",
                    "dst_path": dst_dir.to_string_lossy()
                }),
            ))
            .await
            .unwrap();
        assert_eq!(r.status(), StatusCode::OK);
        let bytes = axum::body::to_bytes(r.into_body(), 1024 * 64)
            .await
            .unwrap();
        let body: serde_json::Value = serde_json::from_slice(&bytes).unwrap();
        assert_eq!(body["succeeded"], 0, "{} must not overwrite", uri);
        assert_eq!(body["failed"], 1, "{} must report collision failure", uri);
        assert_eq!(std::fs::read_to_string(&dst_existing).unwrap(), "DST_KEEP");
        assert_eq!(std::fs::read_to_string(&src_file).unwrap(), "SRC_BYTES");
    }

    // Local batch-rename phase-two rollback
    let r_rb = app
        .clone()
        .oneshot(post_json(
            "/api/fm/batch-rename/execute",
            json!({
                "medium": "local",
                "drive_id": "",
                "items": [{
                    "id": batch_a.to_string_lossy(),
                    "parent_id": allowed_root.to_string_lossy(),
                    "old_name": "batch_a.txt",
                    "new_name": "batch_b.txt",
                    "is_dir": false,
                    "changed": true,
                    "conflict": null
                }]
            }),
        ))
        .await
        .unwrap();
    assert_eq!(r_rb.status(), StatusCode::OK);
    let rb_bytes = axum::body::to_bytes(r_rb.into_body(), 1024 * 64)
        .await
        .unwrap();
    let rb_body: serde_json::Value = serde_json::from_slice(&rb_bytes).unwrap();
    assert_eq!(rb_body["succeeded"], 0);
    assert_eq!(rb_body["failed"], 1);
    assert_eq!(std::fs::read_to_string(&batch_a).unwrap(), "ALPHA");
    assert_eq!(std::fs::read_to_string(&batch_b).unwrap(), "BETA");
    assert!(
        !std::fs::read_dir(&allowed_root)
            .unwrap()
            .flatten()
            .any(|e| e.file_name().to_string_lossy().starts_with(".__sf_tmp_")),
        "no .__sf_tmp_* temp files may remain"
    );

    // Cloud-to-local download symlink trap rejection
    #[cfg(unix)]
    {
        std::os::unix::fs::symlink(&outside_dir, dst_dir.join("\u{FF0E}\u{FF0E}")).unwrap();
        let r_dl = app
            .clone()
            .oneshot(post_json(
                "/api/fm/copy",
                json!({
                    "src_medium": "gdrive",
                    "src_drive_id": "drv-ro",
                    "item_ids": ["node-trav-dir"],
                    "dst_medium": "local",
                    "dst_path": dst_dir.to_string_lossy()
                }),
            ))
            .await
            .unwrap();
        assert_eq!(r_dl.status(), StatusCode::OK);
        let dl_bytes = axum::body::to_bytes(r_dl.into_body(), 1024 * 64)
            .await
            .unwrap();
        let dl_body: serde_json::Value = serde_json::from_slice(&dl_bytes).unwrap();
        assert!(dl_body["failed"].as_u64().unwrap_or(0) >= 1);
    }

    // Locked cloud writes all return 403 FORBIDDEN
    let locked_calls = vec![
        (
            "cloud mkdir",
            post_json(
                "/api/fm/mkdir",
                json!({
                    "medium": "gdrive",
                    "drive_id": "drv-ro",
                    "parent_id": "drv-ro",
                    "name": "LockedDir"
                }),
            ),
        ),
        (
            "cloud rename",
            post_json(
                "/api/fm/rename",
                json!({
                    "medium": "gdrive",
                    "drive_id": "drv-ro",
                    "item_id": "node-ro-1",
                    "new_name": "new.nfo"
                }),
            ),
        ),
        (
            "cloud batch-rename",
            post_json(
                "/api/fm/batch-rename/execute",
                json!({
                    "medium": "gdrive",
                    "drive_id": "drv-ro",
                    "items": [{
                        "id": "node-ro-1",
                        "parent_id": "drv-ro",
                        "old_name": "movie.nfo",
                        "new_name": "movie2.nfo",
                        "is_dir": false,
                        "changed": true,
                        "conflict": null
                    }]
                }),
            ),
        ),
        (
            "cloud delete",
            post_json(
                "/api/fm/delete",
                json!({
                    "medium": "gdrive",
                    "drive_id": "drv-ro",
                    "item_ids": ["node-ro-1"]
                }),
            ),
        ),
        (
            "gdrive->gdrive copy",
            post_json(
                "/api/fm/copy",
                json!({
                    "src_medium": "gdrive",
                    "src_drive_id": "drv-ro",
                    "item_ids": ["node-ro-1"],
                    "dst_medium": "gdrive",
                    "dst_drive_id": "drv-ro",
                    "dst_folder_id": "drv-ro"
                }),
            ),
        ),
        (
            "gdrive->gdrive move",
            post_json(
                "/api/fm/move",
                json!({
                    "src_medium": "gdrive",
                    "src_drive_id": "drv-ro",
                    "item_ids": ["node-ro-1"],
                    "dst_medium": "gdrive",
                    "dst_drive_id": "drv-ro",
                    "dst_folder_id": "drv-ro"
                }),
            ),
        ),
        (
            "cloud save-content",
            put_json(
                "/api/fm/file-content",
                json!({
                    "medium": "gdrive",
                    "drive_id": "drv-ro",
                    "item_id": "node-ro-1",
                    "content": "blocked"
                }),
            ),
        ),
        (
            "local->gdrive upload",
            post_json(
                "/api/fm/copy",
                json!({
                    "src_medium": "local",
                    "item_ids": [src_file.to_string_lossy()],
                    "dst_medium": "gdrive",
                    "dst_drive_id": "drv-ro",
                    "dst_folder_id": "drv-ro"
                }),
            ),
        ),
        (
            "gdrive->gdrive cross-drive move with empty src_drive_id",
            post_json(
                "/api/fm/move",
                json!({
                    "src_medium": "gdrive",
                    "src_drive_id": "",
                    "item_ids": ["node-ro-1"],
                    "dst_medium": "gdrive",
                    "dst_drive_id": "drv-rw",
                    "dst_folder_id": "drv-rw"
                }),
            ),
        ),
        (
            "gdrive->gdrive cross-drive delete_source with spoofed src_drive_id",
            post_json(
                "/api/fm/copy",
                json!({
                    "src_medium": "gdrive",
                    "src_drive_id": "drv-rw",
                    "item_ids": ["node-ro-1"],
                    "dst_medium": "gdrive",
                    "dst_drive_id": "drv-rw",
                    "dst_folder_id": "drv-rw",
                    "delete_source": true
                }),
            ),
        ),
    ];

    for (label, req) in locked_calls {
        let r = app.clone().oneshot(req).await.unwrap();
        assert_eq!(
            r.status(),
            StatusCode::FORBIDDEN,
            "{} must return 403 FORBIDDEN when read_only_lock=true",
            label
        );
    }

    // Sibling directory sharing the allowed root's string prefix must not bypass confinement
    let prefix_sibling = tmp.path().join("library_evil");
    std::fs::create_dir_all(&prefix_sibling).unwrap();
    let prefix_secret = prefix_sibling.join("leak.txt");
    std::fs::write(&prefix_secret, "PREFIX_SECRET").unwrap();

    let prefix_delete = app
        .clone()
        .oneshot(post_json(
            "/api/fm/delete",
            json!({
                "medium": "local",
                "item_ids": [prefix_secret.to_string_lossy()]
            }),
        ))
        .await
        .unwrap();
    assert_eq!(
        prefix_delete.status(),
        StatusCode::FORBIDDEN,
        "sibling-prefix path outside allowed root must be rejected"
    );
    assert!(
        prefix_secret.exists(),
        "sibling-prefix target must remain untouched"
    );

    // NUL byte in filename must be rejected with 400 Bad Request
    let nul_mkdir = app
        .clone()
        .oneshot(post_json(
            "/api/fm/mkdir",
            json!({
                "medium": "local",
                "parent_path": allowed_root.to_string_lossy(),
                "name": "bad\0name"
            }),
        ))
        .await
        .unwrap();
    assert_eq!(nul_mkdir.status(), StatusCode::BAD_REQUEST);

    // Traversal in parent_path escaping allowed root must be rejected with 403 Forbidden
    let traversal_parent = format!("{}/../outside", allowed_root.to_string_lossy());
    let trav_mkdir = app
        .oneshot(post_json(
            "/api/fm/mkdir",
            json!({
                "medium": "local",
                "parent_path": traversal_parent,
                "name": "escaped_dir"
            }),
        ))
        .await
        .unwrap();
    assert_eq!(trav_mkdir.status(), StatusCode::FORBIDDEN);
    assert!(!outside_dir.join("escaped_dir").exists());
}
