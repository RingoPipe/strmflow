use super::super::*;
use crate::api::test_support::*;
use crate::api::*;
use axum::body::Body;
use axum::http::{header, Request, StatusCode};
use serde_json::json;

#[tokio::test]
async fn test_put_config_preserves_oauth_draft_and_restore_query_updates_it() {
    use tower::ServiceExt;

    let tmp = tempfile::tempdir().expect("tempdir");
    let mut init_cfg = AppConfig::default();
    init_cfg.auth.enabled = true;
    init_cfg.auth.api_token = "oauth-draft-guard-token".into();
    let state = build_test_api_state(tmp.path(), &init_cfg);
    let app = build_router(state.clone());

    // Capture a stale config snapshot before generating an OAuth URL.
    let mut stale_settings_cfg = redact_config(init_cfg.clone());
    stale_settings_cfg.google.qps_limit = 7.5;
    stale_settings_cfg.oauth_draft.account_remark = "Stale Remark".into();
    stale_settings_cfg.oauth_draft.redirect_uri = "https://stale.example.com/callback".into();
    stale_settings_cfg.oauth_draft.scope_mode = "readonly".into();

    // Generate an OAuth URL to persist a fresh oauth_draft in SQLite.
    let oauth_req_body = json!({
        "account_remark": "Custom Desktop OAuth",
        "reuse_account_id": "acc-reuse-1",
        "client_id": "live-client-id.apps.googleusercontent.com",
        "client_secret": "live-client-secret",
        "redirect_uri": "http://127.0.0.1:53682/",
        "scope_mode": "readwrite",
        "custom_scopes": ["https://www.googleapis.com/auth/drive"]
    });
    let oauth_resp = app
        .clone()
        .oneshot(
            Request::builder()
                .method("POST")
                .uri("/api/oauth/url")
                .header(header::CONTENT_TYPE, "application/json")
                .header(header::AUTHORIZATION, "Bearer oauth-draft-guard-token")
                .body(Body::from(oauth_req_body.to_string()))
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(oauth_resp.status(), StatusCode::OK);

    // Normal System Settings save must apply unrelated settings while preserving oauth_draft intact.
    let save_resp = app
        .clone()
        .oneshot(
            Request::builder()
                .method("PUT")
                .uri("/api/config")
                .header(header::CONTENT_TYPE, "application/json")
                .header(header::AUTHORIZATION, "Bearer oauth-draft-guard-token")
                .body(Body::from(
                    serde_json::to_string(&stale_settings_cfg).unwrap(),
                ))
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(save_resp.status(), StatusCode::OK);

    let after_settings = state.coord.db.load_config().unwrap();
    assert_eq!(after_settings.google.qps_limit, 7.5);
    assert_eq!(
        after_settings.oauth_draft.account_remark,
        "Custom Desktop OAuth"
    );
    assert_eq!(after_settings.oauth_draft.reuse_account_id, "acc-reuse-1");
    assert_eq!(
        after_settings.oauth_draft.redirect_uri,
        "http://127.0.0.1:53682/"
    );
    assert_eq!(after_settings.oauth_draft.scope_mode, "readwrite");
    assert_eq!(
        after_settings.oauth_draft.client_id,
        "live-client-id.apps.googleusercontent.com"
    );
    assert_eq!(
        after_settings.oauth_draft.client_secret,
        "live-client-secret"
    );

    // Full backup restore (?restore=true) updates non-secret oauth_draft fields while keeping redacted secrets.
    let mut restored_cfg = redact_config(after_settings.clone());
    restored_cfg.oauth_draft.account_remark = "Restored Backup Account".into();
    restored_cfg.oauth_draft.redirect_uri =
        "https://restored.example.com/api/oauth/callback".into();
    restored_cfg.oauth_draft.scope_mode = "full_admin_all".into();
    let restore_resp = app
        .oneshot(
            Request::builder()
                .method("PUT")
                .uri("/api/config?restore=true")
                .header(header::CONTENT_TYPE, "application/json")
                .header(header::AUTHORIZATION, "Bearer oauth-draft-guard-token")
                .body(Body::from(serde_json::to_string(&restored_cfg).unwrap()))
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(restore_resp.status(), StatusCode::OK);

    let after_restore = state.coord.db.load_config().unwrap();
    assert_eq!(
        after_restore.oauth_draft.account_remark,
        "Restored Backup Account"
    );
    assert_eq!(
        after_restore.oauth_draft.redirect_uri,
        "https://restored.example.com/api/oauth/callback"
    );
    assert_eq!(after_restore.oauth_draft.scope_mode, "full_admin_all");
    assert_eq!(
        after_restore.oauth_draft.client_id,
        "live-client-id.apps.googleusercontent.com"
    );
    assert_eq!(
        after_restore.oauth_draft.client_secret,
        "live-client-secret"
    );

    state.coord.shutdown_log_writer().await;
}

#[tokio::test]
async fn test_put_config_preserves_file_manager_roots_from_fm_api_and_restore_updates_them() {
    use tower::ServiceExt;

    let tmp = tempfile::tempdir().expect("tempdir");
    let media_tmp = tempfile::tempdir().expect("media tempdir");
    let custom_root = media_tmp.path().join("movies");
    let restored_root = media_tmp.path().join("restored");
    std::fs::create_dir_all(&custom_root).unwrap();
    std::fs::create_dir_all(&restored_root).unwrap();

    let mut init_cfg = AppConfig::default();
    init_cfg.logging.log_save_enabled = false;
    init_cfg.auth.enabled = true;
    init_cfg.auth.api_token = "fm-roots-guard-token".into();
    let state = build_test_api_state(tmp.path(), &init_cfg);
    let app = build_router(state.clone());

    let mut stale_settings_cfg = redact_config(init_cfg.clone());
    stale_settings_cfg.google.qps_limit = 6.5;
    assert!(stale_settings_cfg.file_manager_roots.is_empty());

    // Add a FileManager root out of band via POST /api/fm/roots
    let add_resp = app
        .clone()
        .oneshot(
            Request::builder()
                .method("POST")
                .uri("/api/fm/roots")
                .header(header::CONTENT_TYPE, "application/json")
                .header(header::AUTHORIZATION, "Bearer fm-roots-guard-token")
                .body(Body::from(
                    json!({
                        "name": "Movies",
                        "path": custom_root.to_string_lossy()
                    })
                    .to_string(),
                ))
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(add_resp.status(), StatusCode::OK);
    let added_body = axum::body::to_bytes(add_resp.into_body(), 1024 * 64)
        .await
        .unwrap();
    let added_root: FileManagerRoot = serde_json::from_slice(&added_body).unwrap();
    assert_eq!(added_root.name, "Movies");

    // Submitting a stale AppConfig snapshot must preserve the newly added root in SQLite and HTTP 200
    let save_resp = app
        .clone()
        .oneshot(
            Request::builder()
                .method("PUT")
                .uri("/api/config")
                .header(header::CONTENT_TYPE, "application/json")
                .header(header::AUTHORIZATION, "Bearer fm-roots-guard-token")
                .body(Body::from(
                    serde_json::to_string(&stale_settings_cfg).unwrap(),
                ))
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(save_resp.status(), StatusCode::OK);
    let save_body = axum::body::to_bytes(save_resp.into_body(), 1024 * 64)
        .await
        .unwrap();
    let save_cfg_resp: AppConfig = serde_json::from_slice(&save_body).unwrap();
    assert_eq!(save_cfg_resp.google.qps_limit, 6.5);
    assert_eq!(save_cfg_resp.file_manager_roots.len(), 1);
    assert_eq!(save_cfg_resp.file_manager_roots[0].id, added_root.id);

    let after_save = state.coord.db.load_config().unwrap();
    assert_eq!(after_save.file_manager_roots.len(), 1);
    assert_eq!(after_save.file_manager_roots[0].id, added_root.id);

    // Deleting the root via DELETE /api/fm/roots/:id must not be undone by a stale PUT /api/config
    let del_resp = app
        .clone()
        .oneshot(
            Request::builder()
                .method("DELETE")
                .uri(format!("/api/fm/roots/{}", added_root.id))
                .header(header::AUTHORIZATION, "Bearer fm-roots-guard-token")
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(del_resp.status(), StatusCode::OK);

    // Replacing the removed directory with a regular file makes it a broken root on disk;
    // a stale PUT /api/config (!restore) must skip FS validation and succeed
    std::fs::remove_dir_all(&custom_root).unwrap();
    std::fs::write(&custom_root, b"not-a-directory").unwrap();

    let mut stale_with_deleted_root = save_cfg_resp.clone();
    stale_with_deleted_root.google.qps_limit = 7.0;
    let save_after_del = app
        .clone()
        .oneshot(
            Request::builder()
                .method("PUT")
                .uri("/api/config")
                .header(header::CONTENT_TYPE, "application/json")
                .header(header::AUTHORIZATION, "Bearer fm-roots-guard-token")
                .body(Body::from(
                    serde_json::to_string(&stale_with_deleted_root).unwrap(),
                ))
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(save_after_del.status(), StatusCode::OK);
    let after_del_save = state.coord.db.load_config().unwrap();
    assert_eq!(after_del_save.google.qps_limit, 7.0);
    assert!(after_del_save.file_manager_roots.is_empty());

    // Restoring a missing root via ?restore=true must still validate on disk and return 400
    let broken_restore_resp = app
        .clone()
        .oneshot(
            Request::builder()
                .method("PUT")
                .uri("/api/config?restore=true")
                .header(header::CONTENT_TYPE, "application/json")
                .header(header::AUTHORIZATION, "Bearer fm-roots-guard-token")
                .body(Body::from(
                    serde_json::to_string(&stale_with_deleted_root).unwrap(),
                ))
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(broken_restore_resp.status(), StatusCode::BAD_REQUEST);

    // Explicit backup restore (?restore=true) still replaces file_manager_roots
    let mut restore_cfg = redact_config(after_del_save);
    restore_cfg.file_manager_roots.push(FileManagerRoot {
        id: "fmroot-restored".into(),
        name: "Restored".into(),
        path: restored_root.to_string_lossy().to_string(),
    });
    let restore_resp = app
        .oneshot(
            Request::builder()
                .method("PUT")
                .uri("/api/config?restore=true")
                .header(header::CONTENT_TYPE, "application/json")
                .header(header::AUTHORIZATION, "Bearer fm-roots-guard-token")
                .body(Body::from(serde_json::to_string(&restore_cfg).unwrap()))
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(restore_resp.status(), StatusCode::OK);
    let after_restore = state.coord.db.load_config().unwrap();
    assert_eq!(after_restore.file_manager_roots.len(), 1);
    assert_eq!(after_restore.file_manager_roots[0].id, "fmroot-restored");

    state.coord.shutdown_log_writer().await;
}

#[tokio::test]
async fn test_put_config_rejects_deleting_referenced_mount_check_and_allows_restore() {
    use tower::ServiceExt;

    let (_tmp, db, app) = build_test_app();
    let token = db.load_config().unwrap().auth.api_token;
    let strm_tmp = tempfile::TempDir::new().unwrap();
    let strm_dir = strm_tmp.path().join("strm_mount_integrity");
    std::fs::create_dir_all(&strm_dir).unwrap();

    let mut init_cfg = db.load_config().unwrap();
    init_cfg.mount_checks = vec![
        CloudStatusRule {
            id: "mc-bound".into(),
            name: "GD 主挂载".into(),
            enabled: true,
            sign_file: String::new(),
            sign_file_url: String::new(),
        },
        CloudStatusRule {
            id: "mc-unbound".into(),
            name: "备用挂载".into(),
            enabled: true,
            sign_file: String::new(),
            sign_file_url: String::new(),
        },
    ];
    db.save_config(&init_cfg).await.unwrap();

    let mut task_a = sample_valid_sync_task(&strm_dir);
    task_a.id = "task-bound-a".into();
    task_a.name = "电影库同步".into();
    task_a.mount_check_group_id = "mc-bound".into();
    db.upsert_task(&task_a).await.unwrap();

    let mut task_b = sample_valid_sync_task(&strm_dir);
    task_b.id = "task-bound-b".into();
    task_b.name = "剧集库同步".into();
    task_b.mount_check_group_id = "mc-bound".into();
    db.upsert_task(&task_b).await.unwrap();

    // Legacy task referencing an already-missing rule should not block unrelated updates.
    let mut legacy_task = sample_valid_sync_task(&strm_dir);
    legacy_task.id = "task-legacy-missing".into();
    legacy_task.name = "历史遗留任务".into();
    legacy_task.mount_check_group_id = "mc-deleted-long-ago".into();
    db.upsert_task(&legacy_task).await.unwrap();

    // Non-restore PUT removing a referenced rule returns 409 with bound task names.
    let mut remove_bound_cfg = redact_config(init_cfg.clone());
    remove_bound_cfg.mount_checks.retain(|r| r.id != "mc-bound");
    let conflict_resp = app
        .clone()
        .oneshot(
            Request::builder()
                .method("PUT")
                .uri("/api/config")
                .header(header::CONTENT_TYPE, "application/json")
                .header(header::AUTHORIZATION, format!("Bearer {}", token))
                .body(Body::from(
                    serde_json::to_string(&remove_bound_cfg).unwrap(),
                ))
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(conflict_resp.status(), StatusCode::CONFLICT);
    let conflict_body = read_json_body(conflict_resp).await;
    let err_msg = conflict_body["error"].as_str().unwrap_or_default();
    assert!(
        err_msg.contains("电影库同步") && err_msg.contains("剧集库同步"),
        "expected bound task names in 409 error, got: {}",
        err_msg
    );
    assert!(
        db.load_config()
            .unwrap()
            .mount_checks
            .iter()
            .any(|r| r.id == "mc-bound"),
        "bound mount check rule must remain persisted after 409"
    );

    // Removing an unbound rule succeeds even when a legacy task has a dangling rule ID.
    let mut remove_unbound_cfg = redact_config(init_cfg.clone());
    remove_unbound_cfg
        .mount_checks
        .retain(|r| r.id != "mc-unbound");
    let ok_resp = app
        .clone()
        .oneshot(
            Request::builder()
                .method("PUT")
                .uri("/api/config")
                .header(header::CONTENT_TYPE, "application/json")
                .header(header::AUTHORIZATION, format!("Bearer {}", token))
                .body(Body::from(
                    serde_json::to_string(&remove_unbound_cfg).unwrap(),
                ))
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(ok_resp.status(), StatusCode::OK);
    let after_unbound = db.load_config().unwrap();
    assert_eq!(after_unbound.mount_checks.len(), 1);
    assert_eq!(after_unbound.mount_checks[0].id, "mc-bound");

    // Restore query bypasses the deletion guard so backup restoration keeps working.
    let mut restore_cfg = redact_config(after_unbound);
    restore_cfg.mount_checks.clear();
    let restore_resp = app
        .oneshot(
            Request::builder()
                .method("PUT")
                .uri("/api/config?restore=true")
                .header(header::CONTENT_TYPE, "application/json")
                .header(header::AUTHORIZATION, format!("Bearer {}", token))
                .body(Body::from(serde_json::to_string(&restore_cfg).unwrap()))
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(restore_resp.status(), StatusCode::OK);
    assert!(db.load_config().unwrap().mount_checks.is_empty());
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn test_put_config_rechecks_live_tasks_under_writer_sem_for_mount_check_races() {
    let tmp = tempfile::tempdir().unwrap();
    let strm_tmp = tempfile::tempdir().unwrap();
    let strm_dir = strm_tmp.path().join("strm_mount_race");
    std::fs::create_dir_all(&strm_dir).unwrap();

    let mut init_cfg = AppConfig::default();
    init_cfg.auth.enabled = false;
    init_cfg.logging.log_save_enabled = false;
    init_cfg.strm_defaults.default_strm_output_root = strm_dir.to_string_lossy().to_string();
    init_cfg.mount_checks = vec![CloudStatusRule {
        id: "mc-1".into(),
        name: "主挂载".into(),
        enabled: true,
        sign_file: String::new(),
        sign_file_url: String::new(),
    }];

    let state = build_test_api_state(tmp.path(), &init_cfg);

    // Pause PUT /api/config in blocking FS validation while a task concurrently binds to mc-1.
    let held_permits = state
        .blocking_fs_semaphore
        .clone()
        .acquire_many_owned(BLOCKING_FS_CONCURRENCY as u32)
        .await
        .unwrap();

    let mut delete_mc1_cfg = redact_config(init_cfg.clone());
    delete_mc1_cfg.mount_checks.clear();
    let state_del = state.clone();
    let del_handle =
        tokio::spawn(async move { put_config(State(state_del), Json(delete_mc1_cfg)).await });

    tokio::time::sleep(std::time::Duration::from_millis(50)).await;
    assert!(!del_handle.is_finished());

    let mut task_t1 = sample_valid_sync_task(&strm_dir);
    task_t1.id = "task-race-1".into();
    task_t1.name = "并发绑定任务T1".into();
    task_t1.mount_check_group_id = "mc-1".into();
    state.coord.db.upsert_task(&task_t1).await.unwrap();

    drop(held_permits);
    let del_err = del_handle.await.unwrap().unwrap_err();
    assert_eq!(del_err.0, StatusCode::CONFLICT);
    let del_msg = del_err.1 .0["error"].as_str().unwrap_or_default();
    assert!(
        del_msg.contains("并发绑定任务T1"),
        "expected bound task name in 409 error, got: {}",
        del_msg
    );
    assert!(
        state
            .coord
            .db
            .load_config()
            .unwrap()
            .mount_checks
            .iter()
            .any(|r| r.id == "mc-1"),
        "mc-1 must remain persisted after concurrent bind conflict"
    );

    // Pause PUT /api/config editing mc-1 while a concurrent commit adds mc-2 and binds T2.
    let held_permits = state
        .blocking_fs_semaphore
        .clone()
        .acquire_many_owned(BLOCKING_FS_CONCURRENCY as u32)
        .await
        .unwrap();

    let mut edit_mc1_cfg = redact_config(state.coord.db.load_config().unwrap());
    edit_mc1_cfg.mount_checks[0].name = "主挂载已改名".into();
    let state_edit = state.clone();
    let edit_handle =
        tokio::spawn(async move { put_config(State(state_edit), Json(edit_mc1_cfg)).await });

    tokio::time::sleep(std::time::Duration::from_millis(50)).await;
    assert!(!edit_handle.is_finished());

    state
        .coord
        .db
        .update_config(|live| {
            live.mount_checks.push(CloudStatusRule {
                id: "mc-2".into(),
                name: "新增挂载".into(),
                enabled: true,
                sign_file: String::new(),
                sign_file_url: String::new(),
            });
            Ok(())
        })
        .await
        .unwrap();

    let mut task_t2 = sample_valid_sync_task(&strm_dir);
    task_t2.id = "task-race-2".into();
    task_t2.name = "并发新增绑定任务T2".into();
    task_t2.mount_check_group_id = "mc-2".into();
    state.coord.db.upsert_task(&task_t2).await.unwrap();

    drop(held_permits);
    let edit_err = edit_handle.await.unwrap().unwrap_err();
    assert_eq!(edit_err.0, StatusCode::CONFLICT);
    let edit_msg = edit_err.1 .0["error"].as_str().unwrap_or_default();
    assert!(
        edit_msg.contains("并发新增绑定任务T2"),
        "expected concurrently bound task T2 in 409 error, got: {}",
        edit_msg
    );
    assert!(
        state
            .coord
            .db
            .load_config()
            .unwrap()
            .mount_checks
            .iter()
            .any(|r| r.id == "mc-2"),
        "mc-2 must not be dropped by merge_config_diff when bound to T2"
    );

    state.coord.shutdown_log_writer().await;
}
