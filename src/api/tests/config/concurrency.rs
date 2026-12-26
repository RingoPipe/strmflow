use super::super::*;
use crate::api::test_support::*;
use crate::api::*;
use axum::body::Body;
use axum::http::{header, Request, StatusCode};
use serde_json::json;
use std::sync::Arc;

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn test_put_config_respects_blocking_fs_semaphore() {
    use std::time::Duration;
    use tower::ServiceExt;

    let tmp = tempfile::TempDir::new().unwrap();
    let work_tmp = tempfile::TempDir::new().unwrap();
    let mut cfg = AppConfig::default();
    cfg.logging.log_save_enabled = false;
    let token = cfg.auth.api_token.clone();
    let mut state = build_test_api_state(tmp.path(), &cfg);
    let coord = state.coord.clone();
    let bounded_sem = Arc::new(tokio::sync::Semaphore::new(1));
    state.blocking_fs_semaphore = Arc::clone(&bounded_sem);

    let held_permit = bounded_sem.clone().acquire_owned().await.unwrap();
    let app = build_router(state);

    let valid_root = work_tmp.path().join("media_root");
    std::fs::create_dir_all(&valid_root).unwrap();
    let mut candidate = redact_config(cfg);
    candidate.file_manager_roots.push(FileManagerRoot {
        id: "r1".into(),
        name: "Media".into(),
        path: valid_root.to_string_lossy().to_string(),
    });
    let body = serde_json::to_string(&candidate).unwrap();

    let mut handle = tokio::spawn(async move {
        app.oneshot(
            Request::builder()
                .method("PUT")
                .uri("/api/config")
                .header(header::CONTENT_TYPE, "application/json")
                .header(header::AUTHORIZATION, format!("Bearer {}", token))
                .body(Body::from(body))
                .unwrap(),
        )
        .await
        .unwrap()
    });

    assert!(
        tokio::time::timeout(Duration::from_millis(80), &mut handle)
            .await
            .is_err(),
        "put_config must wait when blocking_fs_semaphore is exhausted"
    );

    drop(held_permit);
    let resp = tokio::time::timeout(Duration::from_secs(2), handle)
        .await
        .expect("put_config must complete once blocking_fs_semaphore permit is released")
        .unwrap();
    assert_eq!(resp.status(), StatusCode::OK);
    coord.shutdown_log_writer().await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn test_put_config_respects_login_verify_semaphore_only_when_hashing_new_password() {
    use std::time::Duration;
    use tower::ServiceExt;

    let tmp = tempfile::TempDir::new().unwrap();
    let mut cfg = AppConfig::default();
    cfg.logging.log_save_enabled = false;
    cfg.auth.enabled = true;
    cfg.auth.username = "admin".to_string();
    cfg.auth.password = hash_password("InitialSecret-001!");
    cfg.auth.api_token = "cfg-sem-token-001".to_string();
    let state = build_test_api_state(tmp.path(), &cfg);
    let coord = state.coord.clone();
    let sem = Arc::clone(&state.login_verify_semaphore);
    let app = build_router(state);

    let held_permits = sem
        .acquire_many_owned(LOGIN_VERIFY_CONCURRENCY as u32)
        .await
        .expect("acquire all login_verify_semaphore permits");

    // Unchanged password must succeed even while login_verify_semaphore is saturated.
    let unchanged = redact_config(cfg.clone());
    let unchanged_resp = tokio::time::timeout(
        Duration::from_secs(2),
        app.clone().oneshot(
            Request::builder()
                .method("PUT")
                .uri("/api/config")
                .header(header::CONTENT_TYPE, "application/json")
                .header(header::AUTHORIZATION, "Bearer cfg-sem-token-001")
                .body(Body::from(serde_json::to_string(&unchanged).unwrap()))
                .unwrap(),
        ),
    )
    .await
    .expect("put_config with unchanged password must not block on login_verify_semaphore")
    .unwrap();
    assert_eq!(unchanged_resp.status(), StatusCode::OK);

    // New plaintext password must fail fast with 429 while login_verify_semaphore is saturated.
    let mut new_pw_cfg = redact_config(cfg.clone());
    new_pw_cfg.auth.password = "RotatedSecret-002!".to_string();
    let saturated_resp = tokio::time::timeout(
        Duration::from_secs(2),
        app.clone().oneshot(
            Request::builder()
                .method("PUT")
                .uri("/api/config")
                .header(header::CONTENT_TYPE, "application/json")
                .header(header::AUTHORIZATION, "Bearer cfg-sem-token-001")
                .body(Body::from(serde_json::to_string(&new_pw_cfg).unwrap()))
                .unwrap(),
        ),
    )
    .await
    .expect("put_config with saturated login_verify_semaphore must return 429 immediately")
    .unwrap();
    assert_eq!(saturated_resp.status(), StatusCode::TOO_MANY_REQUESTS);

    // Releasing permits allows plaintext password update to succeed.
    drop(held_permits);
    let ok_resp = tokio::time::timeout(
        Duration::from_secs(5),
        app.oneshot(
            Request::builder()
                .method("PUT")
                .uri("/api/config")
                .header(header::CONTENT_TYPE, "application/json")
                .header(header::AUTHORIZATION, "Bearer cfg-sem-token-001")
                .body(Body::from(serde_json::to_string(&new_pw_cfg).unwrap()))
                .unwrap(),
        ),
    )
    .await
    .expect("put_config must complete once login_verify_semaphore permits are released")
    .unwrap();
    assert_eq!(ok_resp.status(), StatusCode::OK);
    coord.shutdown_log_writer().await;
}

#[tokio::test]
async fn test_put_config_db_failure_isolates_live_gdrive_and_dispatcher_policies() {
    let tmp = tempfile::tempdir().unwrap();
    let mut init_cfg = AppConfig::default();
    init_cfg.auth.enabled = false;
    init_cfg.logging.log_save_enabled = false;
    init_cfg.logging.log_dir.clear();
    init_cfg.strm_defaults.default_strm_output_root.clear();
    init_cfg.google.proxy_url.clear();
    init_cfg.google.qps_limit = 4.0;
    init_cfg.google.list_delay_ms = 250;
    init_cfg.server.block_private_outbound = false;
    init_cfg.server.outbound_allowlist.clear();

    let state = build_test_api_state(tmp.path(), &init_cfg);
    let pre_proxy = state.coord.gdrive.current_proxy_url();
    let pre_qps = state.coord.gdrive.current_qps_limit();
    let pre_list_delay = state.coord.gdrive.list_delay_ms();
    let pre_gdrive_policy = state.coord.gdrive.current_outbound_policy();
    let pre_dispatcher_policy = state.coord.dispatcher.current_outbound_policy();

    // Corrupt app_kv without invalidating config_cache so load_config succeeds while update_config fails.
    state
        .coord
        .db
        .corrupt_kv_row_without_cache_for_test("config", "{not valid json")
        .unwrap();

    let mut next_cfg = redact_config(init_cfg);
    next_cfg.google.proxy_url = "http://proxy.example.com:8080".to_string();
    next_cfg.google.qps_limit = 12.0;
    next_cfg.google.list_delay_ms = 600;
    next_cfg.server.block_private_outbound = true;
    next_cfg.server.outbound_allowlist = vec!["10.0.0.0/8".to_string()];

    let err = put_config(State(state.clone()), Json(next_cfg))
        .await
        .unwrap_err();
    assert_eq!(err.0, StatusCode::INTERNAL_SERVER_ERROR);

    assert_eq!(state.coord.gdrive.current_proxy_url(), pre_proxy);
    assert_eq!(state.coord.gdrive.current_qps_limit(), pre_qps);
    assert_eq!(state.coord.gdrive.list_delay_ms(), pre_list_delay);
    assert_eq!(
        state.coord.gdrive.current_outbound_policy(),
        pre_gdrive_policy
    );
    assert_eq!(
        state.coord.dispatcher.current_outbound_policy(),
        pre_dispatcher_policy
    );

    state.coord.shutdown_log_writer().await;
}

#[tokio::test]
async fn test_put_config_preserves_concurrent_set_log_level_during_blocking_fs_validation() {
    use tower::ServiceExt;

    let tmp = tempfile::tempdir().unwrap();
    let strm_tmp = tempfile::tempdir().unwrap();
    let strm_dir = strm_tmp.path().join("strm_root");
    std::fs::create_dir_all(&strm_dir).unwrap();

    let mut init_cfg = AppConfig::default();
    init_cfg.auth.enabled = false;
    init_cfg.logging.log_save_enabled = false;
    init_cfg.logging.log_dir.clear();
    init_cfg.logging.log_level = "info".to_string();
    init_cfg.server.debounce_seconds = 5;
    init_cfg.strm_defaults.default_strm_output_root.clear();

    let state = build_test_api_state(tmp.path(), &init_cfg);
    let app = build_router(state.clone());

    // Hold all blocking_fs_semaphore permits so put_config pauses after loading its snapshot.
    let held_permits = state
        .blocking_fs_semaphore
        .clone()
        .acquire_many_owned(BLOCKING_FS_CONCURRENCY as u32)
        .await
        .unwrap();

    let mut put_payload = redact_config(init_cfg);
    put_payload.server.debounce_seconds = 42;
    put_payload.strm_defaults.default_strm_output_root = strm_dir.to_string_lossy().to_string();

    let state_for_put = state.clone();
    let put_handle =
        tokio::spawn(async move { put_config(State(state_for_put), Json(put_payload)).await });

    tokio::time::sleep(std::time::Duration::from_millis(50)).await;
    assert!(
        !put_handle.is_finished(),
        "put_config should wait on blocking_fs_semaphore before committing"
    );

    let log_level_req = Request::builder()
        .method("PUT")
        .uri("/api/logs/level")
        .header(header::CONTENT_TYPE, "application/json")
        .body(Body::from(
            serde_json::to_vec(&json!({ "level": "debug" })).unwrap(),
        ))
        .unwrap();
    let log_level_resp = app.oneshot(log_level_req).await.unwrap();
    assert_eq!(log_level_resp.status(), StatusCode::OK);
    assert_eq!(
        state.coord.effective_log_level_info(),
        ("debug".to_string(), "debug".to_string(), false)
    );

    drop(held_permits);
    let Json(saved_resp) = put_handle.await.unwrap().unwrap();
    assert_eq!(saved_resp.server.debounce_seconds, 42);
    assert_eq!(saved_resp.logging.log_level, "debug");

    let cached = state.coord.db.load_config().unwrap();
    assert_eq!(cached.server.debounce_seconds, 42);
    assert_eq!(cached.logging.log_level, "debug");

    let persisted = state.coord.db.reload_config().await.unwrap();
    assert_eq!(persisted.server.debounce_seconds, 42);
    assert_eq!(persisted.logging.log_level, "debug");
    assert_eq!(
        state.coord.effective_log_level_info(),
        ("debug".to_string(), "debug".to_string(), false)
    );

    state.coord.shutdown_log_writer().await;
}

#[tokio::test]
async fn test_put_config_concurrent_non_overlapping_saves_merge_and_preserve_rotated_secrets() {
    let tmp = tempfile::tempdir().unwrap();
    let strm_tmp = tempfile::tempdir().unwrap();
    let strm_dir = strm_tmp.path().join("strm_merge");
    std::fs::create_dir_all(&strm_dir).unwrap();

    let mut init_cfg = AppConfig::default();
    init_cfg.auth.enabled = false;
    init_cfg.logging.log_save_enabled = false;
    init_cfg.logging.log_dir.clear();
    init_cfg.strm_defaults.default_strm_output_root.clear();
    init_cfg.server.debounce_seconds = 5;
    init_cfg.server.fallback_poll_minutes = 15;
    init_cfg.server.block_private_outbound = false;
    init_cfg.server.outbound_allowlist.clear();
    init_cfg.google.qps_limit = 4.0;
    init_cfg.google.list_delay_ms = 250;
    init_cfg.telegram.bot_token = "old-tg-token".to_string();
    init_cfg.emby_servers = vec![EmbyServerConfig {
        id: "emby-1".to_string(),
        name: "Main Emby".to_string(),
        server_type: crate::models::MediaServerType::Emby,
        enabled: true,
        host: "http://127.0.0.1:8096".to_string(),
        public_host: String::new(),
        api_key: "old-emby-key".to_string(),
        time_delay: 1,
        refresh_on_strm: true,
        refresh_on_metadata: true,
        refresh_on_wash: true,
        sync_subtitles_via_strm_assistant: false,
        path_mappings: Vec::new(),
    }];

    let state = build_test_api_state(tmp.path(), &init_cfg);

    let held_permits = state
        .blocking_fs_semaphore
        .clone()
        .acquire_many_owned(BLOCKING_FS_CONCURRENCY as u32)
        .await
        .unwrap();

    // Request A pauses during blocking FS validation while editing debounce, list_delay_ms, and emby_servers[0].name.
    let mut req_a_cfg = redact_config(init_cfg.clone());
    req_a_cfg.server.debounce_seconds = 19;
    req_a_cfg.google.list_delay_ms = 500;
    req_a_cfg.strm_defaults.default_strm_output_root = strm_dir.to_string_lossy().to_string();
    req_a_cfg.emby_servers[0].name = "Main Emby Renamed".to_string();

    let state_a = state.clone();
    let handle_a = tokio::spawn(async move { put_config(State(state_a), Json(req_a_cfg)).await });

    tokio::time::sleep(std::time::Duration::from_millis(50)).await;
    assert!(!handle_a.is_finished());

    // Request B skips blocking FS validation and commits non-overlapping edits plus rotated secrets.
    let mut req_b_cfg = redact_config(init_cfg);
    req_b_cfg.server.fallback_poll_minutes = 45;
    req_b_cfg.server.block_private_outbound = true;
    req_b_cfg.server.outbound_allowlist = vec!["10.1.0.0/16".to_string()];
    req_b_cfg.google.qps_limit = 9.0;
    req_b_cfg.telegram.bot_token = "rotated-tg-token".to_string();
    req_b_cfg.emby_servers[0].api_key = "rotated-emby-key".to_string();

    let Json(saved_b) = put_config(State(state.clone()), Json(req_b_cfg))
        .await
        .unwrap();
    assert_eq!(saved_b.server.fallback_poll_minutes, 45);
    assert!(saved_b.server.block_private_outbound);

    drop(held_permits);
    let Json(saved_a) = handle_a.await.unwrap().unwrap();
    assert_eq!(saved_a.server.debounce_seconds, 19);
    assert_eq!(saved_a.server.fallback_poll_minutes, 45);
    assert_eq!(saved_a.google.list_delay_ms, 500);
    assert_eq!(saved_a.google.qps_limit, 9.0);
    assert!(saved_a.server.block_private_outbound);
    assert_eq!(saved_a.emby_servers[0].name, "Main Emby Renamed");

    let persisted = state.coord.db.reload_config().await.unwrap();
    assert_eq!(persisted.server.debounce_seconds, 19);
    assert_eq!(persisted.server.fallback_poll_minutes, 45);
    assert_eq!(persisted.google.list_delay_ms, 500);
    assert_eq!(persisted.google.qps_limit, 9.0);
    assert!(persisted.server.block_private_outbound);
    assert_eq!(
        persisted.server.outbound_allowlist,
        vec!["10.1.0.0/16".to_string()]
    );
    assert_eq!(persisted.telegram.bot_token, "rotated-tg-token");
    assert_eq!(persisted.emby_servers[0].name, "Main Emby Renamed");
    assert_eq!(persisted.emby_servers[0].api_key, "rotated-emby-key");

    let expected_policy =
        crate::outbound::OutboundPolicy::from_config_and_env(true, &["10.1.0.0/16".to_string()]);
    assert_eq!(state.coord.gdrive.current_qps_limit(), 9.0);
    assert_eq!(state.coord.gdrive.list_delay_ms(), 500);
    assert_eq!(
        state.coord.gdrive.current_outbound_policy(),
        expected_policy
    );
    assert_eq!(
        state.coord.dispatcher.current_outbound_policy(),
        expected_policy
    );

    state.coord.shutdown_log_writer().await;
}

#[tokio::test]
async fn test_commit_sequence_guard_prevents_stale_runtime_policy_overwrite() {
    let tmp = tempfile::tempdir().unwrap();
    let mut init_cfg = AppConfig::default();
    init_cfg.auth.enabled = false;
    init_cfg.logging.log_save_enabled = false;
    init_cfg.logging.log_dir.clear();
    let state = build_test_api_state(tmp.path(), &init_cfg);

    let newer_gdrive = state
        .coord
        .gdrive
        .prepare_reconfigure("", 12.0, true, &["10.2.0.0/16".to_string()])
        .unwrap();
    let mut newer_logging = init_cfg.logging.clone();
    newer_logging.log_level = "debug".to_string();
    assert!(state.coord.apply_committed_runtime_policies(
        2,
        Some(newer_gdrive),
        700,
        true,
        &["10.2.0.0/16".to_string()],
        newer_logging,
        Err("disabled".to_string()),
    ));

    let stale_gdrive = state
        .coord
        .gdrive
        .prepare_reconfigure("", 2.0, false, &[])
        .unwrap();
    let mut stale_logging = init_cfg.logging.clone();
    stale_logging.log_level = "warn".to_string();
    assert!(!state.coord.apply_committed_runtime_policies(
        1,
        Some(stale_gdrive),
        100,
        false,
        &[],
        stale_logging,
        Err("disabled".to_string()),
    ));

    let expected_policy =
        crate::outbound::OutboundPolicy::from_config_and_env(true, &["10.2.0.0/16".to_string()]);
    assert_eq!(state.coord.gdrive.current_qps_limit(), 12.0);
    assert_eq!(state.coord.gdrive.list_delay_ms(), 700);
    assert_eq!(
        state.coord.gdrive.current_outbound_policy(),
        expected_policy
    );
    assert_eq!(
        state.coord.dispatcher.current_outbound_policy(),
        expected_policy
    );
    assert_eq!(
        state.coord.effective_log_level_info(),
        ("debug".to_string(), "debug".to_string(), false)
    );

    // A newer set_log_level commit survives an older full-config apply that has not yet run.
    assert!(state.coord.apply_committed_log_level(4, "warn".to_string()));
    assert!(!state
        .coord
        .apply_committed_log_level(3, "trace".to_string()));
    let mid_gdrive = state
        .coord
        .gdrive
        .prepare_reconfigure("", 15.0, false, &[])
        .unwrap();
    let mut mid_logging = init_cfg.logging.clone();
    mid_logging.log_level = "info".to_string();
    assert!(state.coord.apply_committed_runtime_policies(
        3,
        Some(mid_gdrive),
        333,
        false,
        &[],
        mid_logging,
        Err("disabled".to_string()),
    ));
    assert_eq!(state.coord.gdrive.current_qps_limit(), 15.0);
    assert_eq!(state.coord.gdrive.list_delay_ms(), 333);
    assert_eq!(
        state.coord.effective_log_level_info(),
        ("warn".to_string(), "warn".to_string(), false)
    );

    // Passing None skips gdrive reconfiguration while still updating list_delay, dispatcher, and logging.
    let mut none_gdrive_logging = init_cfg.logging.clone();
    none_gdrive_logging.log_level = "error".to_string();
    assert!(state.coord.apply_committed_runtime_policies(
        5,
        None,
        444,
        true,
        &["10.3.0.0/16".to_string()],
        none_gdrive_logging,
        Err("disabled".to_string()),
    ));
    assert_eq!(state.coord.gdrive.current_qps_limit(), 15.0);
    assert_eq!(
        state.coord.gdrive.current_outbound_policy(),
        crate::outbound::OutboundPolicy::from_config_and_env(false, &[])
    );
    assert_eq!(state.coord.gdrive.list_delay_ms(), 444);
    assert_eq!(
        state.coord.dispatcher.current_outbound_policy(),
        crate::outbound::OutboundPolicy::from_config_and_env(true, &["10.3.0.0/16".to_string()])
    );
    assert_eq!(
        state.coord.effective_log_level_info(),
        ("error".to_string(), "error".to_string(), false)
    );

    state.coord.shutdown_log_writer().await;
}

#[tokio::test]
async fn test_put_config_concurrent_merge_invalid_state_returns_400_without_persisting_or_arming_grace(
) {
    let tmp = tempfile::tempdir().unwrap();
    let strm_tmp = tempfile::tempdir().unwrap();
    let strm_dir = strm_tmp.path().join("strm_merge_invalid");
    std::fs::create_dir_all(&strm_dir).unwrap();

    let mut init_cfg = AppConfig::default();
    init_cfg.auth.enabled = false;
    init_cfg.logging.log_save_enabled = false;
    init_cfg.logging.log_dir.clear();
    init_cfg.strm_defaults.default_strm_output_root.clear();
    init_cfg.server.public_url = "https://panel.example.com".to_string();
    init_cfg.server.restrict_to_domain = false;
    init_cfg.server.gd_webhook_path = "/gd-hook-init".to_string();
    init_cfg.server.gd_webhook_secret = "secret-init".to_string();
    init_cfg.server.block_private_outbound = false;
    init_cfg.google.proxy_url.clear();

    let state = build_test_api_state(tmp.path(), &init_cfg);

    let held_permits = state
        .blocking_fs_semaphore
        .clone()
        .acquire_many_owned(BLOCKING_FS_CONCURRENCY as u32)
        .await
        .unwrap();

    // Request A enables restrict_to_domain and changes gd_webhook_path against the snapshot with public_url set.
    let mut req_a = redact_config(init_cfg.clone());
    req_a.server.restrict_to_domain = true;
    req_a.server.gd_webhook_path = "/gd-hook-a".to_string();
    req_a.strm_defaults.default_strm_output_root = strm_dir.to_string_lossy().to_string();

    let state_a = state.clone();
    let handle_a = tokio::spawn(async move { put_config(State(state_a), Json(req_a)).await });

    tokio::time::sleep(std::time::Duration::from_millis(50)).await;
    assert!(!handle_a.is_finished());

    // Request B clears public_url while restrict_to_domain is still false (valid on its own).
    let mut req_b = redact_config(init_cfg.clone());
    req_b.server.public_url.clear();
    let _ = put_config(State(state.clone()), Json(req_b)).await.unwrap();
    // Clear webhook grace recorded by Request B so we can assert Request A does not arm grace on rejection.
    *state.webhook_grace.lock() = WebhookGraceState::default();

    drop(held_permits);
    let err = handle_a.await.unwrap().unwrap_err();
    assert_eq!(
        err.0,
        StatusCode::BAD_REQUEST,
        "invalid merged config must return HTTP 400 instead of 500"
    );

    let persisted = state.coord.db.reload_config().await.unwrap();
    assert!(!persisted.server.restrict_to_domain);
    assert!(persisted.server.public_url.is_empty());
    assert_eq!(persisted.server.gd_webhook_path, "/gd-hook-init");
    assert!(
        !state
            .webhook_grace
            .lock()
            .matches_grace_path("/gd-hook-init"),
        "rejected merged config must not arm webhook_grace"
    );

    // Concurrent merge of block_private_outbound=true + private proxy_url must also return HTTP 400.
    let held_permits_2 = state
        .blocking_fs_semaphore
        .clone()
        .acquire_many_owned(BLOCKING_FS_CONCURRENCY as u32)
        .await
        .unwrap();
    let base_after_b = state.coord.db.load_config().unwrap();
    let mut req_proxy = redact_config(base_after_b.clone());
    req_proxy.google.proxy_url = "http://127.0.0.1:7890".to_string();
    req_proxy.strm_defaults.default_strm_output_root = strm_dir.to_string_lossy().to_string();

    let state_proxy = state.clone();
    let handle_proxy =
        tokio::spawn(async move { put_config(State(state_proxy), Json(req_proxy)).await });

    tokio::time::sleep(std::time::Duration::from_millis(50)).await;
    assert!(!handle_proxy.is_finished());

    let mut req_strict = redact_config(base_after_b);
    req_strict.server.block_private_outbound = true;
    let _ = put_config(State(state.clone()), Json(req_strict))
        .await
        .unwrap();

    drop(held_permits_2);
    let proxy_err = handle_proxy.await.unwrap().unwrap_err();
    assert_eq!(
        proxy_err.0,
        StatusCode::BAD_REQUEST,
        "merged private proxy under strict outbound policy must return HTTP 400"
    );
    let persisted_2 = state.coord.db.reload_config().await.unwrap();
    assert!(persisted_2.server.block_private_outbound);
    assert!(persisted_2.google.proxy_url.is_empty());

    state.coord.shutdown_log_writer().await;
}
