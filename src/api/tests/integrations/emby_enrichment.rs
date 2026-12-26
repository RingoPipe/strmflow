use super::super::*;
use super::*;
use crate::api::test_support::*;
use crate::api::*;
use axum::body::Body;
use axum::http::{header, Request, StatusCode};
use parking_lot::Mutex;
use serde_json::json;
use std::sync::Arc;
use std::time::Duration;

#[tokio::test]
async fn test_emby_webhook_multipart_enriches_library_metadata_and_poster() {
    use axum::routing::get;
    use tower::ServiceExt;

    let captured_custom = Arc::new(Mutex::new(Vec::<serde_json::Value>::new()));
    let custom_cap = Arc::clone(&captured_custom);

    let mock_app = axum::Router::new()
        .route(
            "/emby/Library/SelectableMediaFolders",
            get(|| async {
                Json(json!([{
                    "Name": "新番连载",
                    "SubFolders": [{ "Path": "/mnt2/strm/pilipili/动漫" }]
                }]))
            }),
        )
        .route(
            "/emby/Items",
            get(|| async {
                Json(json!({
                    "Items": [{
                        "Id": "series-42",
                        "Overview": "系列总剧情简介",
                        "CommunityRating": 8.6,
                        "ProviderIds": { "Tmdb": "261343", "Imdb": "tt35769369" }
                    }]
                }))
            }),
        )
        .route(
            "/emby/Items/series-42/Images/Primary",
            get(|| async {
                (
                    [(header::CONTENT_TYPE, "image/jpeg")],
                    vec![0xFFu8, 0xD8, 0xFF, 0xD9],
                )
            }),
        )
        .route(
            "/notify",
            axum::routing::post(move |Json(payload): Json<serde_json::Value>| {
                let cap = Arc::clone(&custom_cap);
                async move {
                    cap.lock().push(payload);
                    StatusCode::OK
                }
            }),
        );

    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    let mock_handle = tokio::spawn(async move {
        let _ = axum::serve(listener, mock_app).await;
    });

    let tmp = tempfile::TempDir::new().unwrap();
    let mut cfg = AppConfig::default();
    cfg.auth.enabled = false;
    cfg.server.outbound_allowlist = vec!["127.0.0.1".to_string()];
    cfg.emby_webhook.callback_secret = "mp-secret".into();
    cfg.emby_webhook.push_library_new_to_notify = true;
    cfg.emby_servers.push(EmbyServerConfig {
        server_type: crate::models::MediaServerType::Emby,
        id: "emby-1".into(),
        name: "Genshin".into(),
        host: format!("http://{}", addr),
        public_host: String::new(),
        api_key: "test-key".into(),
        enabled: true,
        time_delay: 0,
        refresh_on_strm: true,
        refresh_on_metadata: false,
        refresh_on_wash: true,
        sync_subtitles_via_strm_assistant: false,
        path_mappings: Vec::new(),
    });
    cfg.custom_notify.enabled = true;
    cfg.custom_notify.url = format!("http://{}/notify", addr);
    cfg.custom_notify.method = "POST".into();
    cfg.custom_notify.body_template = r#"{"title":"{{title}}","content":"{{content}}"}"#.into();

    let state = build_test_api_state(tmp.path(), &cfg);
    let app = build_router(state.clone());

    let data_json = serde_json::to_string(&json!({
        "Event": "library.new",
        "Item": {
            "Id": "ep-99",
            "SeriesId": "series-42",
            "Type": "Episode",
            "Name": "第9话",
            "SeriesName": "弹珠汽水瓶里的千岁同学",
            "ParentIndexNumber": 1,
            "IndexNumber": 9,
            "Path": "/mnt2/strm/pilipili/动漫/千岁同学/Season 1/S01E09.strm"
        }
    }))
    .unwrap();
    let boundary = "----EmbyMultipartBoundary";
    let body = format!(
        "--{b}\r\nContent-Disposition: form-data; name=\"data\"\r\nContent-Type: application/json\r\n\r\n{json}\r\n--{b}--\r\n",
        b = boundary,
        json = data_json
    );

    let resp = app
        .oneshot(
            Request::builder()
                .method("POST")
                .uri("/api/webhook/emby?token=mp-secret")
                .header(
                    header::CONTENT_TYPE,
                    format!("multipart/form-data; boundary={}", boundary),
                )
                .body(Body::from(body))
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(resp.status(), StatusCode::OK);

    {
        let payloads = captured_custom.lock();
        assert_eq!(payloads.len(), 1);
        assert_eq!(payloads[0]["title"], "Emby 新媒体入库通知");
        let content = payloads[0]["content"].as_str().unwrap_or_default();
        assert!(content.contains("弹珠汽水瓶里的千岁同学 S01 E09"));
        assert!(content.contains("评分：8.6/10"));
        assert!(content.contains("媒体库：新番连载"));
        assert!(content.contains("TMDB ID：261343"));
        assert!(content.contains("IMDB ID：tt35769369"));
        assert!(content.contains("系列总剧情简介"));
    }

    state.coord.shutdown_log_writer().await;
    mock_handle.abort();
}

#[tokio::test]
async fn test_emby_force_refresh_rejects_unmatched_http_url_without_calling_emby() {
    use std::sync::atomic::{AtomicUsize, Ordering};
    use tower::ServiceExt;

    let tmp = tempfile::TempDir::new().unwrap();
    let emby_hits = Arc::new(AtomicUsize::new(0));
    let hits_clone = Arc::clone(&emby_hits);

    let mock_emby = Router::new().fallback(move || {
        let hits = Arc::clone(&hits_clone);
        async move {
            hits.fetch_add(1, Ordering::SeqCst);
            StatusCode::OK
        }
    });
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    let mock_handle = tokio::spawn(async move {
        let _ = axum::serve(listener, mock_emby).await;
    });

    let mut cfg = AppConfig::default();
    cfg.emby_servers.push(EmbyServerConfig {
        id: "emby-primary".into(),
        name: "Primary".into(),
        server_type: crate::models::MediaServerType::Emby,
        enabled: true,
        host: format!("http://{}", addr),
        public_host: String::new(),
        api_key: "test-key".into(),
        time_delay: 1,
        refresh_on_strm: true,
        refresh_on_metadata: true,
        refresh_on_wash: true,
        sync_subtitles_via_strm_assistant: false,
        path_mappings: vec![],
    });

    let state = build_test_api_state(tmp.path(), &cfg);
    let token = state.coord.db.load_config().unwrap().auth.api_token;
    let app = build_router(state.clone());

    let resp = app
        .oneshot(
            Request::builder()
                .method("POST")
                .uri("/api/emby/force-refresh")
                .header(header::CONTENT_TYPE, "application/json")
                .header(header::AUTHORIZATION, format!("Bearer {}", token))
                .body(Body::from(
                    json!({
                        "target_path": "https://unmatched.example.com/d/Movies/ep1.mkv"
                    })
                    .to_string(),
                ))
                .unwrap(),
        )
        .await
        .unwrap();

    assert_eq!(resp.status(), StatusCode::BAD_REQUEST);
    let body_bytes = to_bytes(resp.into_body(), 1024 * 1024).await.unwrap();
    let body_json: serde_json::Value = serde_json::from_slice(&body_bytes).unwrap();
    let err_msg = body_json["error"].as_str().unwrap_or_default();
    assert!(
        err_msg.contains("unmatched.example.com"),
        "expected clear validation error mentioning unmatched URL, got: {}",
        err_msg
    );
    assert_eq!(
        emby_hits.load(Ordering::SeqCst),
        0,
        "unmatched HTTP URL must make zero calls to Emby"
    );

    state.coord.shutdown_log_writer().await;
    mock_handle.abort();
}

#[tokio::test]
async fn test_emby_force_refresh_rejects_empty_subtitles_only_mode() {
    use tower::ServiceExt;

    let tmp = tempfile::TempDir::new().unwrap();
    let cfg = AppConfig::default();
    let state = build_test_api_state(tmp.path(), &cfg);
    let token = state.coord.db.load_config().unwrap().auth.api_token;
    let app = build_router(state.clone());

    let resp = app
        .oneshot(
            Request::builder()
                .method("POST")
                .uri("/api/emby/force-refresh")
                .header(header::CONTENT_TYPE, "application/json")
                .header(header::AUTHORIZATION, format!("Bearer {}", token))
                .body(Body::from(
                    json!({
                        "target_path": "/strm/Movies/Demo.strm",
                        "refresh_mode": "subtitles_only",
                        "replace_all_metadata": false,
                        "replace_all_images": false,
                        "sync_external_subtitles": false,
                        "extract_missing_media_info": false
                    })
                    .to_string(),
                ))
                .unwrap(),
        )
        .await
        .unwrap();

    assert_eq!(resp.status(), StatusCode::BAD_REQUEST);
    let body_bytes = to_bytes(resp.into_body(), 1024 * 1024).await.unwrap();
    let body_json: serde_json::Value = serde_json::from_slice(&body_bytes).unwrap();
    assert!(
        body_json["error"]
            .as_str()
            .unwrap_or_default()
            .contains("仅神医同步模式"),
        "expected validation error for empty subtitles_only, got: {}",
        body_json
    );

    state.coord.shutdown_log_writer().await;
}

#[tokio::test]
async fn test_emby_force_refresh_inspect_and_pre_pull_keeps_sync_state_consistent() {
    use crate::metadata::{
        compute_file_md5, evaluate_cloud_alive_metadata, AliveMetaDecision, CloudAliveMetaInput,
    };
    use crate::models::{
        CloudNode, DriveRecord, GoogleAccount, GoogleAuthType, MetaConflictPolicy,
        MetaDownloadSource, MetaLocalOnlyPolicy, SyncTask,
    };
    use axum::extract::State as AxumState;
    use axum::http::Uri;
    use axum::routing::{get, post};
    use tokio::sync::Mutex;
    use tower::ServiceExt;

    let tmp = tempfile::TempDir::new().unwrap();
    let strm_root = tmp.path().join("strm").join("Anime");
    let mount_root = tmp.path().join("mount").join("Anime");
    let show_strm = strm_root.join("ShowA");
    let show_mount = mount_root.join("ShowA");
    std::fs::create_dir_all(&show_strm).unwrap();
    std::fs::create_dir_all(&show_mount).unwrap();

    let nfo_bytes = b"<tvshow><title>ShowA</title></tvshow>";
    let cloud_poster_bytes = b"cloud-poster-v2-bytes";
    let local_poster_bytes = b"emby-scraped-poster-v1";
    let cloud_banner_bytes = b"cloud-banner-bytes";

    std::fs::write(show_mount.join("tvshow.nfo"), nfo_bytes).unwrap();
    std::fs::write(show_mount.join("poster.jpg"), cloud_poster_bytes).unwrap();
    std::fs::write(show_mount.join("banner.jpg"), cloud_banner_bytes).unwrap();

    // Local has identical tvshow.nfo, different poster.jpg, and is missing banner.jpg.
    std::fs::write(show_strm.join("tvshow.nfo"), nfo_bytes).unwrap();
    std::fs::write(show_strm.join("poster.jpg"), local_poster_bytes).unwrap();

    let nfo_md5 = compute_file_md5(&show_mount.join("tvshow.nfo")).unwrap();
    let poster_md5 = compute_file_md5(&show_mount.join("poster.jpg")).unwrap();
    let banner_md5 = compute_file_md5(&show_mount.join("banner.jpg")).unwrap();

    let refresh_queries: Arc<Mutex<Vec<String>>> = Arc::new(Mutex::new(Vec::new()));
    let mock_emby = Router::new()
        .route(
            "/emby/Items",
            get(|| async { Json(json!({ "Items": [{ "Id": "show-a" }] })) }),
        )
        .route(
            "/emby/Items/:id/Refresh",
            post(
                |AxumState(queries): AxumState<Arc<Mutex<Vec<String>>>>, uri: Uri| async move {
                    queries
                        .lock()
                        .await
                        .push(uri.query().unwrap_or_default().to_string());
                    StatusCode::NO_CONTENT
                },
            ),
        )
        .with_state(Arc::clone(&refresh_queries));
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    let emby_handle = tokio::spawn(async move {
        let _ = axum::serve(listener, mock_emby).await;
    });

    let mut cfg = AppConfig::default();
    cfg.emby_servers.push(EmbyServerConfig {
        id: "emby-local".into(),
        name: "LocalEmby".into(),
        server_type: crate::models::MediaServerType::Emby,
        enabled: true,
        host: format!("http://{}", addr),
        public_host: String::new(),
        api_key: "test-key".into(),
        time_delay: 0,
        refresh_on_strm: true,
        refresh_on_metadata: true,
        refresh_on_wash: true,
        sync_subtitles_via_strm_assistant: false,
        path_mappings: vec![],
    });

    let data_dir = tmp.path().join("data");
    std::fs::create_dir_all(&data_dir).unwrap();
    let state = build_test_api_state(&data_dir, &cfg);
    let token = state.coord.db.load_config().unwrap().auth.api_token;

    let acc = GoogleAccount {
        id: "acc-1".into(),
        name: "Acc1".into(),
        email: "acc1@example.com".into(),
        auth_type: GoogleAuthType::OAuth,
        client_id: String::new(),
        client_secret: String::new(),
        refresh_token: String::new(),
        sa_private_key: String::new(),
        sa_project_id: String::new(),
        sa_token_uri: String::new(),
        qps_limit: None,
        enabled: true,
        read_only_lock: true,
        oauth_scopes: String::new(),
        created_at: chrono::Utc::now(),
    };
    state.coord.db.upsert_account(&acc).await.unwrap();

    let drive = DriveRecord {
        drive_id: "drv-anime".into(),
        account_id: "acc-1".into(),
        watch_account_id: String::new(),
        pool_id: String::new(),
        pull_concurrency_mode: "auto".into(),
        pull_concurrency: 0,
        pull_stream_cap: 0,
        pull_calibrated_at: None,
        drive_name: "gdshare".into(),
        remark: String::new(),
        is_team_drive: true,
        start_page_token: "1".into(),
        watch_channel_id: String::new(),
        watch_resource_id: String::new(),
        watch_expiration: None,
        total_nodes: 6,
        last_full_sync_at: None,
        last_inc_sync_at: None,
        provider_type: Default::default(),
        provider_config_json: "{}".to_string(),
    };
    state.coord.db.upsert_drive(&drive).await.unwrap();

    let task = SyncTask {
        id: "task-anime".into(),
        name: "AnimeTask".into(),
        enabled: true,
        drive_id: "drv-anime".into(),
        cloud_monitor_path: "/gdshare/Anime".into(),
        local_mount_root: mount_root.to_string_lossy().to_string(),
        strm_output_dir: strm_root.to_string_lossy().to_string(),
        meta_download_source: MetaDownloadSource::LocalMount,
        meta_exts: ".nfo;.jpg;.png".into(),
        max_meta_size_mb: 1,
        conflict_policy: MetaConflictPolicy::NewerWins,
        local_only_policy: MetaLocalOnlyPolicy::KeepLocal,
        ..Default::default()
    };
    state.coord.db.upsert_task(&task).await.unwrap();

    let nodes = vec![
        CloudNode {
            id: "drv-anime".into(),
            drive_id: "drv-anime".into(),
            parent_id: String::new(),
            name: "gdshare".into(),
            is_dir: true,
            size: 0,
            mime_type: "application/vnd.google-apps.folder".into(),
            md5_checksum: String::new(),
            modified_time: 1000,
            trashed: false,
            shortcut_target_id: String::new(),
            shortcut_target_mime: String::new(),
        },
        CloudNode {
            id: "dir-anime".into(),
            drive_id: "drv-anime".into(),
            parent_id: "drv-anime".into(),
            name: "Anime".into(),
            is_dir: true,
            size: 0,
            mime_type: "application/vnd.google-apps.folder".into(),
            md5_checksum: String::new(),
            modified_time: 1000,
            trashed: false,
            shortcut_target_id: String::new(),
            shortcut_target_mime: String::new(),
        },
        CloudNode {
            id: "dir-show-a".into(),
            drive_id: "drv-anime".into(),
            parent_id: "dir-anime".into(),
            name: "ShowA".into(),
            is_dir: true,
            size: 0,
            mime_type: "application/vnd.google-apps.folder".into(),
            md5_checksum: String::new(),
            modified_time: 1000,
            trashed: false,
            shortcut_target_id: String::new(),
            shortcut_target_mime: String::new(),
        },
        CloudNode {
            id: "meta-nfo".into(),
            drive_id: "drv-anime".into(),
            parent_id: "dir-show-a".into(),
            name: "tvshow.nfo".into(),
            is_dir: false,
            size: nfo_bytes.len() as i64,
            mime_type: "application/xml".into(),
            md5_checksum: nfo_md5,
            modified_time: 1000,
            trashed: false,
            shortcut_target_id: String::new(),
            shortcut_target_mime: String::new(),
        },
        CloudNode {
            id: "meta-poster".into(),
            drive_id: "drv-anime".into(),
            parent_id: "dir-show-a".into(),
            name: "poster.jpg".into(),
            is_dir: false,
            size: cloud_poster_bytes.len() as i64,
            mime_type: "image/jpeg".into(),
            md5_checksum: poster_md5.clone(),
            modified_time: 1000,
            trashed: false,
            shortcut_target_id: String::new(),
            shortcut_target_mime: String::new(),
        },
        CloudNode {
            id: "meta-banner".into(),
            drive_id: "drv-anime".into(),
            parent_id: "dir-show-a".into(),
            name: "banner.jpg".into(),
            is_dir: false,
            size: cloud_banner_bytes.len() as i64,
            mime_type: "image/jpeg".into(),
            md5_checksum: banner_md5.clone(),
            modified_time: 1000,
            trashed: false,
            shortcut_target_id: String::new(),
            shortcut_target_mime: String::new(),
        },
        CloudNode {
            id: "meta-huge".into(),
            drive_id: "drv-anime".into(),
            parent_id: "dir-show-a".into(),
            name: "huge.jpg".into(),
            is_dir: false,
            size: 2 * 1024 * 1024,
            mime_type: "image/jpeg".into(),
            md5_checksum: String::new(),
            modified_time: 1000,
            trashed: false,
            shortcut_target_id: String::new(),
            shortcut_target_mime: String::new(),
        },
    ];
    state.coord.db.upsert_nodes_batch(&nodes).await.unwrap();

    let app = build_router(state.clone());

    // Inspect via cloud path returns exact 4-bucket counts.
    let inspect_resp = app
        .clone()
        .oneshot(
            Request::builder()
                .method("POST")
                .uri("/api/emby/force-refresh/inspect")
                .header(header::CONTENT_TYPE, "application/json")
                .header(header::AUTHORIZATION, format!("Bearer {}", token))
                .body(Body::from(
                    json!({ "target_path": "/gdshare/Anime/ShowA" }).to_string(),
                ))
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(inspect_resp.status(), StatusCode::OK);
    let inspect_json: serde_json::Value = serde_json::from_slice(
        &to_bytes(inspect_resp.into_body(), 1024 * 1024)
            .await
            .unwrap(),
    )
    .unwrap();
    assert_eq!(inspect_json["cloud_meta_count"], 4);
    assert_eq!(inspect_json["missing_local_count"], 1);
    assert_eq!(inspect_json["diff_local_count"], 1);
    assert_eq!(inspect_json["synced_identical_count"], 1);
    assert_eq!(inspect_json["oversized_count"], 1);
    assert_eq!(inspect_json["can_pull_cloud_meta"], true);
    assert_eq!(inspect_json["matched_task"]["task_name"], "AnimeTask");

    // missing_only pulls banner.jpg without overwriting local poster.jpg, then triggers Default scan.
    let missing_resp = app
        .clone()
        .oneshot(
            Request::builder()
                .method("POST")
                .uri("/api/emby/force-refresh")
                .header(header::CONTENT_TYPE, "application/json")
                .header(header::AUTHORIZATION, format!("Bearer {}", token))
                .body(Body::from(
                    json!({
                        "target_path": show_strm.to_string_lossy(),
                        "refresh_mode": "scan_files",
                        "cloud_meta_sync": "missing_only",
                        "replace_all_metadata": false,
                        "replace_all_images": false
                    })
                    .to_string(),
                ))
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(missing_resp.status(), StatusCode::OK);
    let missing_json: serde_json::Value = serde_json::from_slice(
        &to_bytes(missing_resp.into_body(), 1024 * 1024)
            .await
            .unwrap(),
    )
    .unwrap();
    assert_eq!(missing_json["meta_downloaded"], 1);
    assert_eq!(missing_json["partial_failure"], false);
    assert_eq!(
        std::fs::read(show_strm.join("banner.jpg")).unwrap(),
        cloud_banner_bytes
    );
    assert_eq!(
        std::fs::read(show_strm.join("poster.jpg")).unwrap(),
        local_poster_bytes
    );
    assert_eq!(
        evaluate_cloud_alive_metadata(
            &task,
            CloudAliveMetaInput {
                local_path: &show_strm.join("banner.jpg"),
                cloud_size: cloud_banner_bytes.len() as i64,
                cloud_md5: &banner_md5,
                cloud_mtime: 1000,
                allowed_for_upload: true,
            },
        ),
        AliveMetaDecision::NoOp
    );

    // overwrite replaces diff poster.jpg while skipping already-identical tvshow.nfo & banner.jpg.
    let overwrite_resp = app
        .oneshot(
            Request::builder()
                .method("POST")
                .uri("/api/emby/force-refresh")
                .header(header::CONTENT_TYPE, "application/json")
                .header(header::AUTHORIZATION, format!("Bearer {}", token))
                .body(Body::from(
                    json!({
                        "target_path": show_strm.to_string_lossy(),
                        "refresh_mode": "scan_files",
                        "cloud_meta_sync": "overwrite",
                        "replace_all_metadata": false,
                        "replace_all_images": false
                    })
                    .to_string(),
                ))
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(overwrite_resp.status(), StatusCode::OK);
    let overwrite_json: serde_json::Value = serde_json::from_slice(
        &to_bytes(overwrite_resp.into_body(), 1024 * 1024)
            .await
            .unwrap(),
    )
    .unwrap();
    assert_eq!(overwrite_json["meta_downloaded"], 1);
    assert_eq!(
        std::fs::read(show_strm.join("poster.jpg")).unwrap(),
        cloud_poster_bytes
    );
    assert_eq!(
        evaluate_cloud_alive_metadata(
            &task,
            CloudAliveMetaInput {
                local_path: &show_strm.join("poster.jpg"),
                cloud_size: cloud_poster_bytes.len() as i64,
                cloud_md5: &poster_md5,
                cloud_mtime: 1000,
                allowed_for_upload: true,
            },
        ),
        AliveMetaDecision::NoOp
    );

    let queries = refresh_queries.lock().await.clone();
    assert_eq!(queries.len(), 2);
    assert!(queries.iter().all(
        |q| q.contains("MetadataRefreshMode=Default") && q.contains("ImageRefreshMode=Default")
    ));

    state.coord.shutdown_log_writer().await;
    emby_handle.abort();
}

#[tokio::test]
async fn test_emby_force_refresh_partial_failure_returns_counts_and_warn_log() {
    use axum::routing::{get, post};
    use tower::ServiceExt;

    let tmp = tempfile::TempDir::new().unwrap();
    let ok_emby = Router::new()
        .route(
            "/emby/Items",
            get(|| async { Json(json!({ "Items": [{ "Id": "ep-ok" }] })) }),
        )
        .route(
            "/emby/Items/:id/Refresh",
            post(|| async { StatusCode::NO_CONTENT }),
        );
    let ok_listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let ok_addr = ok_listener.local_addr().unwrap();
    let ok_handle = tokio::spawn(async move {
        let _ = axum::serve(ok_listener, ok_emby).await;
    });

    let bad_emby = Router::new().route(
        "/emby/Items",
        get(|| async { StatusCode::INTERNAL_SERVER_ERROR }),
    );
    let bad_listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let bad_addr = bad_listener.local_addr().unwrap();
    let bad_handle = tokio::spawn(async move {
        let _ = axum::serve(bad_listener, bad_emby).await;
    });

    let mut cfg = AppConfig::default();
    cfg.emby_servers.push(EmbyServerConfig {
        id: "emby-ok".into(),
        name: "Primary".into(),
        server_type: crate::models::MediaServerType::Emby,
        enabled: true,
        host: format!("http://{}", ok_addr),
        public_host: String::new(),
        api_key: "test-key".into(),
        time_delay: 0,
        refresh_on_strm: true,
        refresh_on_metadata: true,
        refresh_on_wash: true,
        sync_subtitles_via_strm_assistant: false,
        path_mappings: vec![],
    });
    cfg.emby_servers.push(EmbyServerConfig {
        id: "emby-bad".into(),
        name: "Secondary".into(),
        server_type: crate::models::MediaServerType::Emby,
        enabled: true,
        host: format!("http://{}", bad_addr),
        public_host: String::new(),
        api_key: "test-key".into(),
        time_delay: 0,
        refresh_on_strm: true,
        refresh_on_metadata: true,
        refresh_on_wash: true,
        sync_subtitles_via_strm_assistant: false,
        path_mappings: vec![],
    });

    let state = build_test_api_state(tmp.path(), &cfg);
    let mut log_rx = state.coord.log_tx.subscribe();
    let token = state.coord.db.load_config().unwrap().auth.api_token;
    let app = build_router(state.clone());

    let resp = app
        .oneshot(
            Request::builder()
                .method("POST")
                .uri("/api/emby/force-refresh")
                .header(header::CONTENT_TYPE, "application/json")
                .header(header::AUTHORIZATION, format!("Bearer {}", token))
                .body(Body::from(
                    json!({
                        "target_path": "/strm/Movies/Demo.strm",
                        "replace_all_metadata": false,
                        "replace_all_images": true
                    })
                    .to_string(),
                ))
                .unwrap(),
        )
        .await
        .unwrap();

    assert_eq!(resp.status(), StatusCode::OK);
    let body_bytes = to_bytes(resp.into_body(), 1024 * 1024).await.unwrap();
    let body_json: serde_json::Value = serde_json::from_slice(&body_bytes).unwrap();
    assert_eq!(body_json["failed_count"], 1);
    assert_eq!(body_json["partial_failure"], true);
    let results = body_json["results"].as_array().unwrap();
    assert_eq!(results.len(), 2);
    assert!(results[0].as_str().unwrap().contains("Emby [Primary]"));
    assert!(results[1]
        .as_str()
        .unwrap()
        .contains("Emby [Secondary] 刷新失败"));

    let mut emitted = Vec::new();
    while let Ok(entry) = log_rx.try_recv() {
        if entry.scope == "EmbyForceRefresh" {
            emitted.push((entry.level, entry.message));
        }
    }
    assert!(
        emitted
            .iter()
            .any(|(lvl, msg)| lvl == "SUCCESS" && msg.contains("Emby [Primary]")),
        "expected SUCCESS log for Primary, got: {:?}",
        emitted
    );
    assert!(
        emitted
            .iter()
            .any(|(lvl, msg)| lvl == "WARN" && msg.contains("Emby [Secondary] 刷新失败")),
        "expected WARN log for Secondary, got: {:?}",
        emitted
    );

    state.coord.shutdown_log_writer().await;
    ok_handle.abort();
    bad_handle.abort();
}

#[tokio::test]
async fn test_emby_debounced_season_drop_defers_enrichment_and_runs_single_pass_on_flush() {
    use std::sync::atomic::{AtomicUsize, Ordering};

    let tmp = tempfile::TempDir::new().unwrap();
    let emby_items_hits = Arc::new(AtomicUsize::new(0));
    let emby_folders_hits = Arc::new(AtomicUsize::new(0));
    let mp_hits = Arc::new(AtomicUsize::new(0));
    let captured_custom = Arc::new(parking_lot::Mutex::new(Vec::<serde_json::Value>::new()));
    let (delivered_tx, mut delivered_rx) = tokio::sync::watch::channel(false);

    let items_srv = Arc::clone(&emby_items_hits);
    let folders_srv = Arc::clone(&emby_folders_hits);
    let mp_srv = Arc::clone(&mp_hits);
    let custom_srv = Arc::clone(&captured_custom);
    let done_tx = delivered_tx.clone();

    let mock_router = axum::Router::new()
        .route(
            "/emby/Items",
            axum::routing::get(move || {
                let hits = Arc::clone(&items_srv);
                async move {
                    hits.fetch_add(1, Ordering::SeqCst);
                    Json(json!({
                        "Items": [
                            {
                                "Id": "series-season-drop",
                                "Type": "Series",
                                "Name": "Frieren",
                                "Overview": "Enriched series overview",
                                "CommunityRating": 9.2,
                                "ProductionYear": 2023,
                                "ProviderIds": { "Tmdb": "209867" }
                            }
                        ]
                    }))
                }
            }),
        )
        .route(
            "/emby/Library/SelectableMediaFolders",
            axum::routing::get(move || {
                let hits = Arc::clone(&folders_srv);
                async move {
                    hits.fetch_add(1, Ordering::SeqCst);
                    Json(json!([
                        {
                            "Name": "AnimeLibrary",
                            "SubFolders": [{ "Path": "/media/anime" }]
                        }
                    ]))
                }
            }),
        )
        .route(
            "/api/v1/media/recognize",
            axum::routing::get(move || {
                let hits = Arc::clone(&mp_srv);
                async move {
                    hits.fetch_add(1, Ordering::SeqCst);
                    Json(json!({
                        "meta_info": { "resource_pix": "1080p" },
                        "media_info": { "tmdb_id": 209867 }
                    }))
                }
            }),
        )
        .route(
            "/notify",
            axum::routing::post(move |Json(body): Json<serde_json::Value>| {
                let cap = Arc::clone(&custom_srv);
                let tx = done_tx.clone();
                async move {
                    cap.lock().push(body);
                    let _ = tx.send(true);
                    StatusCode::OK
                }
            }),
        );

    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    let mock_handle = tokio::spawn(async move {
        let _ = axum::serve(listener, mock_router).await;
    });

    let mut cfg = AppConfig::default();
    cfg.emby_webhook.callback_secret = "debounce-secret".into();
    cfg.emby_webhook.push_library_new_to_notify = true;
    cfg.telegram.enabled = true;
    cfg.telegram.notify_emby_event = true;
    cfg.telegram.emby_aggregate_window_secs = 1;
    cfg.emby_servers.push(EmbyServerConfig {
        id: "emby-debounce".into(),
        name: "MockEmby".into(),
        server_type: crate::models::MediaServerType::Emby,
        enabled: true,
        host: format!("http://{}", addr),
        public_host: String::new(),
        api_key: "emby-key".into(),
        time_delay: 1,
        refresh_on_strm: true,
        refresh_on_metadata: true,
        refresh_on_wash: true,
        sync_subtitles_via_strm_assistant: false,
        path_mappings: vec![],
    });
    cfg.moviepilot.enabled = true;
    cfg.moviepilot.host = format!("http://{}", addr);
    cfg.moviepilot.enable_recognize_fallback = true;
    cfg.custom_notify.enabled = true;
    cfg.custom_notify.name = "MockNotify".into();
    cfg.custom_notify.url = format!("http://{}/notify", addr);
    cfg.custom_notify.method = "POST".into();
    cfg.custom_notify.body_template = r#"{"title":"{{title}}","content":"{{content}}"}"#.into();

    let state = build_test_api_state(tmp.path(), &cfg);

    for (ep, path, provider_ids) in [
        (1u32, "/media/anime/Frieren/Season 1/S01E01.strm", json!({})),
        (
            2u32,
            "/media/anime/Frieren/Season 1/S01E02.strm",
            json!({ "Imdb": "tt22248376" }),
        ),
        (3u32, "/media/anime/Frieren/Season 1/S01E03.strm", json!({})),
    ] {
        let status = send_emby_webhook_request(
            state.clone(),
            "/api/webhook/emby?token=debounce-secret",
            json!({
                "Event": "library.new",
                "Item": {
                    "Id": format!("ep-{}", ep),
                    "SeriesId": "series-season-drop",
                    "Type": "Episode",
                    "Name": format!("Episode {}", ep),
                    "SeriesName": "Frieren",
                    "ParentIndexNumber": 1,
                    "IndexNumber": ep,
                    "Path": path,
                    "ProviderIds": provider_ids
                }
            }),
        )
        .await;
        assert_eq!(status, StatusCode::OK);
    }

    assert_eq!(
        emby_items_hits.load(Ordering::SeqCst),
        0,
        "debounced webhooks must return HTTP 200 without inline Emby item enrichment"
    );
    assert_eq!(
        emby_folders_hits.load(Ordering::SeqCst),
        0,
        "debounced webhooks must return HTTP 200 without inline Emby library lookup"
    );
    assert_eq!(
        mp_hits.load(Ordering::SeqCst),
        0,
        "debounced webhooks must return HTTP 200 without inline MoviePilot calls"
    );

    tokio::time::timeout(Duration::from_secs(5), delivered_rx.wait_for(|&done| done))
        .await
        .expect("debounced season batch should flush and deliver notification")
        .unwrap();

    assert_eq!(
        emby_items_hits.load(Ordering::SeqCst),
        1,
        "flushed season batch must run Emby item enrichment once"
    );
    assert_eq!(
        emby_folders_hits.load(Ordering::SeqCst),
        1,
        "flushed season batch must run Emby library lookup once"
    );
    assert!(
        mp_hits.load(Ordering::SeqCst) <= 1,
        "flushed season batch must run MoviePilot recognize at most once"
    );

    let payloads = captured_custom.lock().clone();
    assert_eq!(payloads.len(), 1);
    let content = payloads[0]["content"].as_str().unwrap_or_default();
    assert!(
        content.contains("S01 E01-E03"),
        "expected merged episode range S01 E01-E03, got: {}",
        content
    );
    assert!(
        content.contains("9.2/10"),
        "expected enriched rating, got: {}",
        content
    );
    assert!(
        content.contains("AnimeLibrary"),
        "expected enriched library name, got: {}",
        content
    );
    assert!(
        content.contains("Enriched series overview"),
        "expected enriched overview, got: {}",
        content
    );
    assert!(
        content.contains("tt22248376"),
        "expected episode 2 fallback imdb_id to be preserved via merge_emby_cards, got: {}",
        content
    );

    assert!(
        state
            .coord
            .dispatcher
            .shutdown_drain(Duration::from_secs(2))
            .await
    );
    state.coord.shutdown_log_writer().await;
    mock_handle.abort();
}

#[tokio::test]
async fn test_emby_audit_and_inspect_validation_boundaries() {
    use tower::ServiceExt;

    let (_tmp, db, app) = build_test_app();
    let mut cfg = db.load_config().unwrap();
    cfg.auth.enabled = false;
    cfg.emby_servers.push(EmbyServerConfig {
        id: "emby-audit-srv".to_string(),
        name: "Audit Server".to_string(),
        server_type: MediaServerType::Emby,
        enabled: true,
        host: "http://127.0.0.1:8096".to_string(),
        public_host: String::new(),
        api_key: "secret-key".to_string(),
        time_delay: 1,
        refresh_on_strm: true,
        refresh_on_metadata: true,
        refresh_on_wash: true,
        sync_subtitles_via_strm_assistant: false,
        path_mappings: Vec::new(),
    });
    db.save_config(&cfg).await.unwrap();

    let missing_srv = app
        .clone()
        .oneshot(
            Request::builder()
                .method("POST")
                .uri("/api/emby/no-such-server/audit")
                .header(header::CONTENT_TYPE, "application/json")
                .body(Body::from(r#"{}"#))
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(missing_srv.status(), StatusCode::NOT_FOUND);

    let missing_task = app
        .clone()
        .oneshot(
            Request::builder()
                .method("POST")
                .uri("/api/emby/emby-audit-srv/audit")
                .header(header::CONTENT_TYPE, "application/json")
                .body(Body::from(r#"{"task_id":"no-such-task"}"#))
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(missing_task.status(), StatusCode::BAD_REQUEST);

    let empty_inspect = app
        .clone()
        .oneshot(
            Request::builder()
                .method("POST")
                .uri("/api/emby/force-refresh/inspect")
                .header(header::CONTENT_TYPE, "application/json")
                .body(Body::from(r#"{"target_path":"   "}"#))
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(empty_inspect.status(), StatusCode::BAD_REQUEST);

    let unmatched_url_inspect = app
        .oneshot(
            Request::builder()
                .method("POST")
                .uri("/api/emby/force-refresh/inspect")
                .header(header::CONTENT_TYPE, "application/json")
                .body(Body::from(
                    r#"{"target_path":"HTTPS://unmatched.example/Movies/Test.mkv"}"#,
                ))
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(unmatched_url_inspect.status(), StatusCode::BAD_REQUEST);
}

#[tokio::test]
async fn test_jellyfin_strm_audit_contract_and_force_refresh_boundaries() {
    let tmp = tempfile::TempDir::new().unwrap();
    let data_dir = tmp.path().join("data");
    let strm_root = tmp.path().join("strm");
    let movies_dir = strm_root.join("Movies");
    std::fs::create_dir_all(&data_dir).unwrap();
    std::fs::create_dir_all(&movies_dir).unwrap();

    let indexed_strm = movies_dir.join("Indexed.strm");
    let unindexed_strm = movies_dir.join("Unindexed.strm");
    let invalid_strm = movies_dir.join("Broken.strm");
    std::fs::write(&indexed_strm, "https://cdn.example/Indexed.mkv\n").unwrap();
    std::fs::write(&unindexed_strm, "https://cdn.example/Unindexed.mkv\n").unwrap();
    std::fs::write(&invalid_strm, "   \n").unwrap();

    let indexed_path_for_srv = indexed_strm.to_string_lossy().to_string();
    let ghost_path_for_srv = movies_dir.join("Ghost.strm").to_string_lossy().to_string();

    let mock_jf = Router::new()
        .route(
            "/Library/VirtualFolders",
            axum::routing::get(|| async {
                Json(json!([{
                    "Name": "Movies",
                    "ItemId": "lib-movies",
                    "Locations": ["/strm/Movies"]
                }]))
            }),
        )
        .route(
            "/Items",
            axum::routing::get(move || {
                let indexed = indexed_path_for_srv.clone();
                let ghost = ghost_path_for_srv.clone();
                async move {
                    Json(json!({
                        "TotalRecordCount": 2,
                        "Items": [
                            { "Id": "jf-1", "Name": "Indexed", "Type": "Movie", "Path": indexed },
                            { "Id": "jf-2", "Name": "Ghost", "Type": "Movie", "Path": ghost }
                        ]
                    }))
                }
            }),
        );
    let jf_listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let jf_addr = jf_listener.local_addr().unwrap();
    let jf_handle = tokio::spawn(async move {
        let _ = axum::serve(jf_listener, mock_jf).await;
    });

    let mock_err_srv = Router::new().route(
        "/Items",
        axum::routing::get(|| async { StatusCode::INTERNAL_SERVER_ERROR }),
    );
    let err_listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let err_addr = err_listener.local_addr().unwrap();
    let err_handle = tokio::spawn(async move {
        let _ = axum::serve(err_listener, mock_err_srv).await;
    });

    let mut cfg = AppConfig::default();
    cfg.server.block_private_outbound = false;
    cfg.strm_defaults.default_strm_output_root = strm_root.to_string_lossy().to_string();
    cfg.emby_servers = vec![
        EmbyServerConfig {
            id: "jf-audit-srv".to_string(),
            name: "Jellyfin Audit".to_string(),
            server_type: MediaServerType::Jellyfin,
            enabled: true,
            host: format!("http://{}", jf_addr),
            public_host: String::new(),
            api_key: "jf-secret-key".to_string(),
            time_delay: 1,
            refresh_on_strm: true,
            refresh_on_metadata: true,
            refresh_on_wash: true,
            sync_subtitles_via_strm_assistant: false,
            path_mappings: Vec::new(),
        },
        EmbyServerConfig {
            id: "jf-err-srv".to_string(),
            name: "Broken Jellyfin".to_string(),
            server_type: MediaServerType::Jellyfin,
            enabled: true,
            host: format!("http://{}", err_addr),
            public_host: String::new(),
            api_key: "jf-secret-key".to_string(),
            time_delay: 1,
            refresh_on_strm: true,
            refresh_on_metadata: true,
            refresh_on_wash: true,
            sync_subtitles_via_strm_assistant: false,
            path_mappings: Vec::new(),
        },
    ];
    let token = cfg.auth.api_token.clone();
    let mut state = build_test_api_state(&data_dir, &cfg);
    state.allowed_local_roots = vec![strm_root.clone()];
    let task = sample_sync_task("task-jf-audit", &strm_root.to_string_lossy());
    state.coord.db.upsert_task(&task).await.unwrap();

    // End-to-end Jellyfin STRM audit returns structured counts and categories.
    let (ok_status, _, ok_body) = call_router(
        state.clone(),
        build_json_request(
            "POST",
            "/api/emby/jf-audit-srv/audit",
            Some(&token),
            r#"{"task_id":"task-jf-audit","check_302":false}"#,
        ),
    )
    .await;
    assert_eq!(ok_status, StatusCode::OK, "body={ok_body}");
    let report: serde_json::Value = serde_json::from_str(&ok_body).unwrap();
    assert_eq!(report["server_item_count"], 2);
    assert_eq!(report["local_strm_count"], 3);
    assert_eq!(report["ghost_server_items"].as_array().unwrap().len(), 1);
    assert_eq!(report["unindexed_local_strms"].as_array().unwrap().len(), 1);
    assert_eq!(report["invalid_strm_files"].as_array().unwrap().len(), 1);

    // Malformed JSON payload must be rejected with 400 Bad Request.
    let (malformed_status, _, _) = call_router(
        state.clone(),
        build_json_request(
            "POST",
            "/api/emby/jf-audit-srv/audit",
            Some(&token),
            "{bad-json",
        ),
    )
    .await;
    assert_eq!(malformed_status, StatusCode::BAD_REQUEST);

    // Upstream 500 error from Jellyfin must map to 400 Bad Request without leaking API key.
    let (upstream_err_status, _, upstream_err_body) = call_router(
        state.clone(),
        build_json_request(
            "POST",
            "/api/emby/jf-err-srv/audit",
            Some(&token),
            r#"{"check_302":false}"#,
        ),
    )
    .await;
    assert_eq!(upstream_err_status, StatusCode::BAD_REQUEST);
    assert!(!upstream_err_body.contains("jf-secret-key"));

    // Force refresh in subtitles_only mode without any subtitle sync flag must return 400.
    let (sub_status, _, _) = call_router(
        state.clone(),
        build_json_request(
            "POST",
            "/api/emby/force-refresh",
            Some(&token),
            json!({
                "target_path": "/strm/Movies",
                "refresh_mode": "subtitles_only",
                "sync_external_subtitles": false,
                "extract_missing_media_info": false
            })
            .to_string(),
        ),
    )
    .await;
    assert_eq!(sub_status, StatusCode::BAD_REQUEST);

    // Malformed JSON on force-refresh must return 400 Bad Request.
    let (bad_refresh_status, _, _) = call_router(
        state.clone(),
        build_json_request("POST", "/api/emby/force-refresh", Some(&token), "{invalid"),
    )
    .await;
    assert_eq!(bad_refresh_status, StatusCode::BAD_REQUEST);

    jf_handle.abort();
    err_handle.abort();
    state.coord.shutdown_log_writer().await;
}
