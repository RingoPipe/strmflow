use super::super::*;
use crate::api::test_support::*;
use crate::api::*;
use axum::body::Body;
use axum::http::{header, Request, StatusCode};
use chrono::Utc;
use serde_json::json;
use std::sync::Arc;

#[tokio::test]
async fn test_dashboard_media_include_emby_false_skips_emby_fanout() {
    use std::sync::atomic::{AtomicUsize, Ordering};

    let emby_hits = Arc::new(AtomicUsize::new(0));
    let hits_info = emby_hits.clone();
    let hits_counts = emby_hits.clone();
    let hits_vfolders = emby_hits.clone();
    let hits_items = emby_hits.clone();

    let mock_emby = Router::new()
        .route(
            "/emby/System/Info",
            get(move || {
                let hits = hits_info.clone();
                async move {
                    hits.fetch_add(1, Ordering::SeqCst);
                    Json(json!({
                        "Id": "emby-uid-1",
                        "ServerName": "Mock Emby"
                    }))
                }
            }),
        )
        .route(
            "/emby/Items/Counts",
            get(move || {
                let hits = hits_counts.clone();
                async move {
                    hits.fetch_add(1, Ordering::SeqCst);
                    Json(json!({
                        "MovieCount": 12,
                        "SeriesCount": 4,
                        "EpisodeCount": 48
                    }))
                }
            }),
        )
        .route(
            "/emby/Library/VirtualFolders",
            get(move || {
                let hits = hits_vfolders.clone();
                async move {
                    hits.fetch_add(1, Ordering::SeqCst);
                    Json(json!([{
                        "Name": "Movies",
                        "ItemId": "lib-1",
                        "Locations": ["/media/movies"]
                    }]))
                }
            }),
        )
        .route(
            "/emby/Items",
            get(move || {
                let hits = hits_items.clone();
                async move {
                    hits.fetch_add(1, Ordering::SeqCst);
                    Json(json!({
                        "Items": [{
                            "Id": "item-1",
                            "Name": "Dune",
                            "Type": "Movie",
                            "ProductionYear": 2021,
                            "DateCreated": "2026-01-02T12:00:00Z",
                            "ImageTags": { "Primary": "tag1" },
                            "Path": "/media/movies/Dune/Dune.strm"
                        }]
                    }))
                }
            }),
        );

    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    tokio::spawn(async move {
        let _ = axum::serve(listener, mock_emby).await;
    });

    let tmp = tempfile::TempDir::new().unwrap();
    let mut cfg = AppConfig::default();
    cfg.auth.enabled = true;
    cfg.auth.api_token = "dashboard-media-token".into();
    cfg.emby_servers = vec![EmbyServerConfig {
        id: "emby-test".into(),
        name: "Mock Emby".into(),
        server_type: crate::models::MediaServerType::Emby,
        enabled: true,
        host: format!("http://{}", addr),
        public_host: String::new(),
        api_key: "stub-key".into(),
        time_delay: 1,
        refresh_on_strm: true,
        refresh_on_metadata: true,
        refresh_on_wash: true,
        sync_subtitles_via_strm_assistant: false,
        path_mappings: vec![],
    }];
    let state = build_test_api_state(tmp.path(), &cfg);

    let now = Utc::now().to_rfc3339();
    state
        .coord
        .db
        .blocking()
        .append_media_activities(&[
            MediaActivityRecord {
                id: 0,
                created_at: now.clone(),
                task_id: "task-1".into(),
                task_name: "Movies Sync".into(),
                action: "added".into(),
                media_title: "Dune".into(),
                episode_label: String::new(),
                file_name: "Dune.mkv".into(),
                rel_path: "Movies/Dune.strm".into(),
                file_size: 2048,
                meta_gc_count: 0,
                poster_url: None,
                emby_web_url: None,
                release_summary: None,
            },
            MediaActivityRecord {
                id: 0,
                created_at: now,
                task_id: "task-2".into(),
                task_name: "Shows Sync".into(),
                action: "deleted".into(),
                media_title: "Severance".into(),
                episode_label: "S01E01".into(),
                file_name: "Severance.S01E01.mkv".into(),
                rel_path: "Shows/Severance/S01E01.strm".into(),
                file_size: 1024,
                meta_gc_count: 1,
                poster_url: None,
                emby_web_url: None,
                release_summary: None,
            },
        ])
        .unwrap();

    // Verify include_emby=false makes zero Emby HTTP requests and returns SQLite activities only
    let req_skip = Request::builder()
        .method("GET")
        .uri("/api/dashboard/media?include_emby=false")
        .header(header::AUTHORIZATION, "Bearer dashboard-media-token")
        .body(Body::empty())
        .unwrap();
    let (st_skip, _, body_skip) = call_router(state.clone(), req_skip).await;
    assert_eq!(st_skip, StatusCode::OK);
    assert_eq!(
        emby_hits.load(Ordering::SeqCst),
        0,
        "include_emby=false must not send any HTTP requests to Emby"
    );
    let resp_skip: DashboardMediaResp = serde_json::from_str(&body_skip).unwrap();
    assert!(!resp_skip.emby_connected);
    assert!(resp_skip.emby_summaries.is_empty());
    assert!(resp_skip.latest_items.is_empty());
    assert_eq!(resp_skip.today_added_count, 0);
    assert_eq!(resp_skip.today_deleted_count, 0);
    assert_eq!(resp_skip.recent_added.len(), 1);
    assert_eq!(resp_skip.recent_added[0].media_title, "Dune");
    assert!(resp_skip.recent_added[0].poster_url.is_none());
    assert!(resp_skip.recent_added[0].emby_web_url.is_none());
    assert_eq!(resp_skip.recent_deleted.len(), 1);
    assert_eq!(resp_skip.recent_deleted[0].media_title, "Severance");

    // Verify default GET /api/dashboard/media preserves full Emby snapshot and poster enrichment
    let req_default = Request::builder()
        .method("GET")
        .uri("/api/dashboard/media")
        .header(header::AUTHORIZATION, "Bearer dashboard-media-token")
        .body(Body::empty())
        .unwrap();
    let (st_default, _, body_default) = call_router(state, req_default).await;
    assert_eq!(st_default, StatusCode::OK);
    assert_eq!(
        emby_hits.load(Ordering::SeqCst),
        4,
        "default /api/dashboard/media must query all 4 Emby dashboard endpoints"
    );
    let resp_default: DashboardMediaResp = serde_json::from_str(&body_default).unwrap();
    assert!(resp_default.emby_connected);
    assert_eq!(resp_default.emby_summaries.len(), 1);
    assert_eq!(resp_default.latest_items.len(), 1);
    assert_eq!(resp_default.today_added_count, 1);
    assert_eq!(resp_default.today_deleted_count, 1);
    assert_eq!(resp_default.recent_added.len(), 1);
    assert_eq!(
        resp_default.recent_added[0].poster_url.as_deref(),
        Some("/api/emby/poster/emby-test/item-1?tag=tag1")
    );
    assert!(resp_default.recent_added[0].emby_web_url.is_some());
}

#[tokio::test]
async fn test_get_overview_uses_aggregates_and_supports_summary_mode() {
    let tmp = tempfile::TempDir::new().unwrap();
    let mut cfg = AppConfig::default();
    cfg.auth.enabled = true;
    cfg.auth.api_token = "overview-test-token".into();
    let state = build_test_api_state(tmp.path(), &cfg);

    {
        let bdb = state.coord.db.blocking();
        bdb.upsert_account(&GoogleAccount {
            id: "acc-ov-1".into(),
            name: "Overview Account".into(),
            email: "ov@example.com".into(),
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
        .unwrap();

        bdb.upsert_drive(&DriveRecord {
            drive_id: "drv-ov-1".into(),
            account_id: "acc-ov-1".into(),
            watch_account_id: String::new(),
            pool_id: String::new(),
            pull_concurrency_mode: "auto".into(),
            pull_concurrency: 0,
            pull_stream_cap: 0,
            pull_calibrated_at: None,
            drive_name: "Movies".into(),
            remark: String::new(),
            is_team_drive: true,
            start_page_token: String::new(),
            watch_channel_id: "watch-chan-1".into(),
            watch_resource_id: "res-1".into(),
            watch_expiration: None,
            total_nodes: 350,
            last_full_sync_at: None,
            last_inc_sync_at: None,
            provider_type: Default::default(),
            provider_config_json: "{}".to_string(),
        })
        .unwrap();

        bdb.upsert_drive(&DriveRecord {
            drive_id: "drv-ov-2".into(),
            account_id: "acc-ov-1".into(),
            watch_account_id: String::new(),
            pool_id: String::new(),
            pull_concurrency_mode: "auto".into(),
            pull_concurrency: 0,
            pull_stream_cap: 0,
            pull_calibrated_at: None,
            drive_name: "Shows".into(),
            remark: String::new(),
            is_team_drive: true,
            start_page_token: String::new(),
            watch_channel_id: String::new(),
            watch_resource_id: String::new(),
            watch_expiration: None,
            total_nodes: 150,
            last_full_sync_at: None,
            last_inc_sync_at: None,
            provider_type: Default::default(),
            provider_config_json: "{}".to_string(),
        })
        .unwrap();

        let make_task = |id: &str, enabled: bool| SyncTask {
            id: id.into(),
            name: format!("Task {}", id),
            enabled,
            drive_id: "drv-ov-1".into(),
            cloud_monitor_path: "/Movies".into(),
            cloud_monitor_folder_id: "drv-ov-1".into(),
            local_mount_root: String::new(),
            strm_output_dir: "/tmp/strm".into(),
            folder_mappings: vec![],
            mount_check_group_id: String::new(),
            realtime_webhook_enabled: false,
            poll_interval_seconds: 0,
            full_sync_interval_hours: 0,
            num_threads: 0,
            meta_download_cap: 0,
            meta_upload_streams: 0,
            meta_upload_cap: 0,
            strm_mode: StrmMode::Cloud,
            cloud_link_type: CloudLinkType::Custom,
            cloud_base_url: "https://example.com".into(),
            cloud_url_suffix: String::new(),
            strm_strip_prefix: String::new(),
            strm_exts: ".mkv".into(),
            min_video_size_mb: 0,
            exclude_keywords: String::new(),
            skip_bdmv_fragments: true,
            force_overwrite_strm: false,
            download_missing_meta: false,
            meta_download_source: MetaDownloadSource::DriveApi,
            meta_exts: ".nfo".into(),
            max_meta_size_mb: 100,
            oversized_meta_approval_enabled: true,
            conflict_policy: MetaConflictPolicy::KeepLocal,
            local_only_policy: MetaLocalOnlyPolicy::KeepLocal,
            upload_meta_whitelist: String::new(),
            enable_paired_orphan_gc: true,
            protect_subtitles_on_delete: false,
            clean_empty_folders: true,
            direct_folder_delete_fastpath: true,
            circuit_breaker_enabled: true,
            max_delete_count: 200,
            max_delete_ratio: 0.15,
            last_run_at: None,
            last_status: String::new(),
        };
        bdb.upsert_task(&make_task("task-ov-1", true)).unwrap();
        bdb.upsert_task(&make_task("task-ov-2", false)).unwrap();

        bdb.save_pending_approval(&PendingApprovalBatch {
            id: "appr-ov-1".into(),
            kind: ApprovalBatchKind::DeleteCircuitBreaker,
            task_id: "task-ov-1".into(),
            task_name: "Task task-ov-1".into(),
            created_at: Utc::now(),
            reason: "delete threshold".into(),
            breaker_meta: None,
            delete_strm_paths: vec!["/tmp/a.strm".into()],
            delete_folder_paths: vec![],
            delete_meta_paths: vec![],
            oversized_meta_items: Vec::new(),
            media_migration_items: Vec::new(),
        })
        .unwrap();

        bdb.append_history(&SyncExecutionStats {
            task_id: "task-ov-1".into(),
            task_name: "Task task-ov-1".into(),
            mode: "incremental".into(),
            ..Default::default()
        })
        .unwrap();
    }

    let _job_guard = state.coord.begin_job(
        "sync",
        "task-ov-1",
        "Task task-ov-1",
        "Syncing overview test",
        "running",
    );

    // Default GET /api/overview preserves recent_history and active_jobs without scanning drives
    state.coord.db.reset_query_stats();
    let req_default = Request::builder()
        .method("GET")
        .uri("/api/overview")
        .header(header::AUTHORIZATION, "Bearer overview-test-token")
        .body(Body::empty())
        .unwrap();
    let (st_default, _, body_default) = call_router(state.clone(), req_default).await;
    assert_eq!(st_default, StatusCode::OK);
    assert_eq!(
        state.coord.db.query_stats().list_drives_calls,
        0,
        "GET /api/overview must not call list_drives"
    );
    let val_default: serde_json::Value = serde_json::from_str(&body_default).unwrap();
    assert_eq!(val_default["total_accounts"], 1);
    assert_eq!(val_default["total_drives"], 2);
    assert_eq!(val_default["total_indexed_nodes"], 500);
    assert_eq!(val_default["total_tasks"], 2);
    assert_eq!(val_default["enabled_tasks"], 1);
    assert_eq!(val_default["active_watches"], 1);
    assert_eq!(val_default["pending_approvals"], 1);
    assert_eq!(val_default["today_completed_tasks"], 1);
    assert_eq!(val_default["history_completed_tasks"], 1);
    assert_eq!(val_default["recent_history"].as_array().unwrap().len(), 1);
    assert_eq!(val_default["active_jobs"].as_array().unwrap().len(), 1);

    // Summary mode returns identical scalar counts with empty recent_history and active_jobs
    state.coord.db.reset_query_stats();
    let req_summary = Request::builder()
        .method("GET")
        .uri("/api/overview?summary=true")
        .header(header::AUTHORIZATION, "Bearer overview-test-token")
        .body(Body::empty())
        .unwrap();
    let (st_summary, _, body_summary) = call_router(state.clone(), req_summary).await;
    assert_eq!(st_summary, StatusCode::OK);
    assert_eq!(
        state.coord.db.query_stats().list_drives_calls,
        0,
        "GET /api/overview?summary=true must not call list_drives"
    );
    let val_summary: serde_json::Value = serde_json::from_str(&body_summary).unwrap();
    assert_eq!(val_summary["total_accounts"], 1);
    assert_eq!(val_summary["total_drives"], 2);
    assert_eq!(val_summary["total_indexed_nodes"], 500);
    assert_eq!(val_summary["total_tasks"], 2);
    assert_eq!(val_summary["enabled_tasks"], 1);
    assert_eq!(val_summary["active_watches"], 1);
    assert_eq!(val_summary["pending_approvals"], 1);
    assert_eq!(val_summary["today_completed_tasks"], 1);
    assert_eq!(val_summary["history_completed_tasks"], 1);
    assert!(val_summary["recent_history"].as_array().unwrap().is_empty());
    assert!(val_summary["active_jobs"].as_array().unwrap().is_empty());
}

#[tokio::test]
#[ignore = "Performance benchmark comparing legacy full-scan overview vs SQLite aggregates and summary=true on a seeded DB"]
async fn bench_get_overview_seeded_latency_and_bytes() {
    let tmp = tempfile::TempDir::new().unwrap();
    let mut cfg = AppConfig::default();
    cfg.auth.enabled = true;
    cfg.auth.api_token = "bench-overview-token".into();
    let state = build_test_api_state(tmp.path(), &cfg);

    {
        let bdb = state.coord.db.blocking();
        for i in 0..50usize {
            bdb.upsert_account(&GoogleAccount {
                id: format!("acc-{}", i),
                name: format!("Account {}", i),
                email: format!("acc{}@example.com", i),
                auth_type: GoogleAuthType::OAuth,
                client_id: "client-id-placeholder".into(),
                client_secret: "client-secret-placeholder".into(),
                refresh_token: "refresh-token-placeholder".into(),
                sa_private_key: String::new(),
                sa_project_id: String::new(),
                sa_token_uri: String::new(),
                oauth_scopes: "https://www.googleapis.com/auth/drive.readonly".into(),
                qps_limit: Some(5.0),
                enabled: true,
                read_only_lock: false,
                created_at: Utc::now(),
            })
            .unwrap();
        }
        for i in 0..50usize {
            bdb.upsert_drive(&DriveRecord {
                drive_id: format!("drv-{}", i),
                account_id: format!("acc-{}", i),
                watch_account_id: String::new(),
                pool_id: String::new(),
                pull_concurrency_mode: "auto".into(),
                pull_concurrency: 4,
                pull_stream_cap: 8,
                pull_calibrated_at: None,
                drive_name: format!("Drive {}", i),
                remark: String::new(),
                is_team_drive: true,
                start_page_token: format!("tok-{}", i),
                watch_channel_id: if i % 2 == 0 {
                    format!("chan-{}", i)
                } else {
                    String::new()
                },
                watch_resource_id: format!("res-{}", i),
                watch_expiration: None,
                total_nodes: 1000 + i as i64,
                last_full_sync_at: None,
                last_inc_sync_at: None,
                provider_type: Default::default(),
                provider_config_json: "{}".to_string(),
            })
            .unwrap();
        }
        for i in 0..100usize {
            bdb.upsert_task(&SyncTask {
                id: format!("task-{}", i),
                name: format!("Task {}", i),
                enabled: i % 3 != 0,
                drive_id: format!("drv-{}", i % 50),
                cloud_monitor_path: "/Movies".into(),
                cloud_monitor_folder_id: format!("drv-{}", i % 50),
                local_mount_root: String::new(),
                strm_output_dir: format!("/tmp/strm/{}", i),
                folder_mappings: vec![],
                mount_check_group_id: String::new(),
                realtime_webhook_enabled: true,
                poll_interval_seconds: 300,
                full_sync_interval_hours: 24,
                num_threads: 4,
                meta_download_cap: 0,
                meta_upload_streams: 0,
                meta_upload_cap: 0,
                strm_mode: StrmMode::Cloud,
                cloud_link_type: CloudLinkType::Custom,
                cloud_base_url: "https://example.com/media".into(),
                cloud_url_suffix: String::new(),
                strm_strip_prefix: String::new(),
                strm_exts: ".mkv,.mp4".into(),
                min_video_size_mb: 0,
                exclude_keywords: String::new(),
                skip_bdmv_fragments: true,
                force_overwrite_strm: false,
                download_missing_meta: false,
                meta_download_source: MetaDownloadSource::DriveApi,
                meta_exts: ".nfo,.jpg".into(),
                max_meta_size_mb: 100,
                oversized_meta_approval_enabled: true,
                conflict_policy: MetaConflictPolicy::KeepLocal,
                local_only_policy: MetaLocalOnlyPolicy::KeepLocal,
                upload_meta_whitelist: String::new(),
                enable_paired_orphan_gc: true,
                protect_subtitles_on_delete: false,
                clean_empty_folders: true,
                direct_folder_delete_fastpath: true,
                circuit_breaker_enabled: true,
                max_delete_count: 200,
                max_delete_ratio: 0.15,
                last_run_at: None,
                last_status: "ok".into(),
            })
            .unwrap();
        }
        for i in 0..50usize {
            bdb.save_pending_approval(&PendingApprovalBatch {
                id: format!("appr-{}", i),
                kind: ApprovalBatchKind::DeleteCircuitBreaker,
                task_id: format!("task-{}", i),
                task_name: format!("Task {}", i),
                created_at: Utc::now(),
                reason: "delete threshold exceeded".into(),
                breaker_meta: None,
                delete_strm_paths: (0..20)
                    .map(|j| format!("/tmp/strm/{}/Movie_{}.strm", i, j))
                    .collect(),
                delete_folder_paths: vec![format!("/tmp/strm/{}/OldFolder", i)],
                delete_meta_paths: vec![],
                oversized_meta_items: Vec::new(),
                media_migration_items: Vec::new(),
            })
            .unwrap();
        }
        for i in 0..15usize {
            bdb.append_history(&SyncExecutionStats {
                task_id: format!("task-{}", i),
                task_name: format!("Task {}", i),
                mode: "incremental".into(),
                sample_actions: (0..20)
                    .map(|j| format!("+ Movies/Show_{}/S01E{:02}.strm", i, j))
                    .collect(),
                ..Default::default()
            })
            .unwrap();
        }
    }

    let iterations = 50usize;
    let legacy_start = std::time::Instant::now();
    for _ in 0..iterations {
        let _ = state
            .coord
            .db
            .run_blocking(|db| {
                let accounts = db.list_accounts()?;
                let drives = db.list_drives()?;
                let tasks = db.list_tasks()?;
                let approvals = db.list_pending_approvals()?;
                let history = db.list_history(15)?;
                let completed = db.count_completed_runs().unwrap_or((0, 0));
                Ok((
                    accounts.len(),
                    drives.len(),
                    tasks.len(),
                    approvals.len(),
                    history.len(),
                    completed,
                ))
            })
            .await
            .unwrap();
    }
    let legacy_us = legacy_start.elapsed().as_micros() / iterations as u128;

    let agg_start = std::time::Instant::now();
    for _ in 0..iterations {
        let _ = state
            .coord
            .db
            .run_blocking(|db| db.get_overview_counts())
            .await
            .unwrap();
    }
    let agg_us = agg_start.elapsed().as_micros() / iterations as u128;

    use tower::ServiceExt;
    let app = build_router(state.clone());

    let default_start = std::time::Instant::now();
    let mut default_bytes = 0usize;
    for _ in 0..iterations {
        let req = Request::builder()
            .method("GET")
            .uri("/api/overview")
            .header(header::AUTHORIZATION, "Bearer bench-overview-token")
            .body(Body::empty())
            .unwrap();
        let resp = app.clone().oneshot(req).await.unwrap();
        assert_eq!(resp.status(), StatusCode::OK);
        let body = axum::body::to_bytes(resp.into_body(), usize::MAX)
            .await
            .unwrap();
        default_bytes = body.len();
    }
    let default_us = default_start.elapsed().as_micros() / iterations as u128;

    let summary_start = std::time::Instant::now();
    let mut summary_bytes = 0usize;
    for _ in 0..iterations {
        let req = Request::builder()
            .method("GET")
            .uri("/api/overview?summary=true")
            .header(header::AUTHORIZATION, "Bearer bench-overview-token")
            .body(Body::empty())
            .unwrap();
        let resp = app.clone().oneshot(req).await.unwrap();
        assert_eq!(resp.status(), StatusCode::OK);
        let body = axum::body::to_bytes(resp.into_body(), usize::MAX)
            .await
            .unwrap();
        summary_bytes = body.len();
    }
    let summary_us = summary_start.elapsed().as_micros() / iterations as u128;

    eprintln!(
        "overview bench ({} iters): legacy_db={}us | agg_db={}us | default_api={}us ({} bytes) | summary_api={}us ({} bytes)",
        iterations, legacy_us, agg_us, default_us, default_bytes, summary_us, summary_bytes
    );
    assert!(summary_bytes < default_bytes);
}

#[tokio::test]
async fn test_get_dashboard_media_limit_clamping_and_bad_request() {
    let tmp = tempfile::TempDir::new().unwrap();
    let mut cfg = AppConfig::default();
    cfg.auth.enabled = true;
    cfg.auth.api_token = "dashboard-limit-token".into();
    let state = build_test_api_state(tmp.path(), &cfg);

    let now = Utc::now();
    let mut records = Vec::new();
    for idx in 0..3 {
        records.push(MediaActivityRecord {
            id: 0,
            created_at: (now - chrono::Duration::seconds(idx)).to_rfc3339(),
            task_id: "t-limit".into(),
            task_name: "Movies".into(),
            action: "added".into(),
            media_title: format!("AddedMovie{idx}"),
            episode_label: String::new(),
            file_name: format!("AddedMovie{idx}.mkv"),
            rel_path: format!("Movies/AddedMovie{idx}.strm"),
            file_size: 1024,
            meta_gc_count: 0,
            poster_url: None,
            emby_web_url: None,
            release_summary: None,
        });
        records.push(MediaActivityRecord {
            id: 0,
            created_at: (now - chrono::Duration::seconds(idx)).to_rfc3339(),
            task_id: "t-limit".into(),
            task_name: "Movies".into(),
            action: "deleted".into(),
            media_title: format!("DeletedMovie{idx}"),
            episode_label: String::new(),
            file_name: format!("DeletedMovie{idx}.mkv"),
            rel_path: format!("Movies/DeletedMovie{idx}.strm"),
            file_size: 1024,
            meta_gc_count: 0,
            poster_url: None,
            emby_web_url: None,
            release_summary: None,
        });
    }
    state
        .coord
        .db
        .blocking()
        .append_media_activities(&records)
        .unwrap();

    let call = |uri: &str| {
        let state = state.clone();
        let uri = uri.to_string();
        async move {
            let req = Request::builder()
                .method("GET")
                .uri(&uri)
                .header(header::AUTHORIZATION, "Bearer dashboard-limit-token")
                .body(Body::empty())
                .unwrap();
            call_router(state, req).await
        }
    };

    let (st_two, _, body_two) = call("/api/dashboard/media?include_emby=false&limit=2").await;
    assert_eq!(st_two, StatusCode::OK);
    let resp_two: DashboardMediaResp = serde_json::from_str(&body_two).unwrap();
    assert_eq!(resp_two.recent_added.len(), 2);
    assert_eq!(resp_two.recent_deleted.len(), 2);

    let (st_zero, _, body_zero) = call("/api/dashboard/media?include_emby=false&limit=0").await;
    assert_eq!(st_zero, StatusCode::OK);
    let resp_zero: DashboardMediaResp = serde_json::from_str(&body_zero).unwrap();
    assert_eq!(resp_zero.recent_added.len(), 1);
    assert_eq!(resp_zero.recent_deleted.len(), 1);

    let (st_high, _, body_high) = call("/api/dashboard/media?include_emby=false&limit=999").await;
    assert_eq!(st_high, StatusCode::OK);
    let resp_high: DashboardMediaResp = serde_json::from_str(&body_high).unwrap();
    assert_eq!(resp_high.recent_added.len(), 3);
    assert_eq!(resp_high.recent_deleted.len(), 3);

    for bad_uri in [
        "/api/dashboard/media?include_emby=false&limit=abc",
        "/api/dashboard/media?include_emby=false&limit=-1",
    ] {
        let (st_bad, _, _) = call(bad_uri).await;
        assert_eq!(
            st_bad,
            StatusCode::BAD_REQUEST,
            "invalid limit query {bad_uri} must return 400"
        );
    }

    state.coord.shutdown_log_writer().await;
}

#[tokio::test]
async fn test_overview_health_signals_full_vs_summary_and_bad_query() {
    let tmp = tempfile::TempDir::new().unwrap();
    let mut cfg = AppConfig::default();
    cfg.auth.enabled = true;
    cfg.auth.api_token = "overview-health-token".into();
    cfg.health_monitor.watch_expiry_warn_hours = 12;
    let state = build_test_api_state(tmp.path(), &cfg);

    let expiring_ms = (Utc::now() + chrono::Duration::hours(2)).timestamp_millis();
    state
        .coord
        .db
        .upsert_drive(&DriveRecord {
            drive_id: "drv-expiring-watch".into(),
            account_id: "acc-1".into(),
            watch_account_id: String::new(),
            pool_id: String::new(),
            pull_concurrency_mode: "auto".into(),
            pull_concurrency: 0,
            pull_stream_cap: 0,
            pull_calibrated_at: None,
            drive_name: "Expiring Watch Drive".into(),
            remark: String::new(),
            is_team_drive: false,
            start_page_token: "100".into(),
            watch_channel_id: "ch-expiring".into(),
            watch_resource_id: "res-expiring".into(),
            watch_expiration: Some(expiring_ms),
            total_nodes: 10,
            last_full_sync_at: None,
            last_inc_sync_at: None,
            provider_type: Default::default(),
            provider_config_json: "{}".into(),
        })
        .await
        .unwrap();

    let failed_run = WorkflowRunRecord {
        id: "wf-run-failed-1".into(),
        workflow_id: "wf-1".into(),
        workflow_name: "Nightly Pipeline".into(),
        trigger_source: "manual".into(),
        status: "failed".into(),
        started_at: Utc::now(),
        duration_ms: 120,
        node_runs: Vec::new(),
        summary: "simulated step failure".into(),
    };
    state
        .coord
        .db
        .append_workflow_run(&failed_run)
        .await
        .unwrap();

    // Full overview includes health signals (watch_alerts and recent_failed_workflows).
    let (st_full, _, body_full) = call_router(
        state.clone(),
        Request::builder()
            .method("GET")
            .uri("/api/overview")
            .header(header::AUTHORIZATION, "Bearer overview-health-token")
            .body(Body::empty())
            .unwrap(),
    )
    .await;
    assert_eq!(st_full, StatusCode::OK, "body={body_full}");
    let full_json: serde_json::Value = serde_json::from_str(&body_full).unwrap();
    assert_eq!(full_json["watch_alerts"].as_array().unwrap().len(), 1);
    assert_eq!(
        full_json["watch_alerts"][0]["drive_id"],
        "drv-expiring-watch"
    );
    assert_eq!(full_json["recent_failed_workflows"], 1);

    // Summary mode omits heavy health alert arrays and workflow failure counts.
    let (st_summary, _, body_summary) = call_router(
        state.clone(),
        Request::builder()
            .method("GET")
            .uri("/api/overview?summary=true")
            .header(header::AUTHORIZATION, "Bearer overview-health-token")
            .body(Body::empty())
            .unwrap(),
    )
    .await;
    assert_eq!(st_summary, StatusCode::OK, "body={body_summary}");
    let summary_json: serde_json::Value = serde_json::from_str(&body_summary).unwrap();
    assert!(summary_json["watch_alerts"].as_array().unwrap().is_empty());
    assert_eq!(summary_json["recent_failed_workflows"], 0);

    // Malformed boolean query parameter returns 400 Bad Request.
    let (st_bad, _, _) = call_router(
        state.clone(),
        Request::builder()
            .method("GET")
            .uri("/api/overview?summary=notabool")
            .header(header::AUTHORIZATION, "Bearer overview-health-token")
            .body(Body::empty())
            .unwrap(),
    )
    .await;
    assert_eq!(st_bad, StatusCode::BAD_REQUEST);

    state.coord.shutdown_log_writer().await;
}
