use super::helpers::*;
use crate::gdrive::drive::parse_file_json;
use crate::gdrive::http::{
    compute_rate_limit_delay, extract_google_api_error_summary, BoundedBodyError,
};
use crate::gdrive::pool::format_all_cooling_error;
use crate::gdrive::*;
use crate::models::GoogleAuthType;
use axum::{routing::get, Json, Router};
use serde_json::json;
use std::sync::atomic::AtomicUsize;

#[test]
fn test_calibration_distinct_projects_hard_caps_and_overrides() {
    // Empty account list always floors at 1 project.
    assert_eq!(count_distinct_projects(&[]), 1);

    let mut sa_explicit_a = make_acc("sa-1", true);
    sa_explicit_a.auth_type = GoogleAuthType::ServiceAccount;
    sa_explicit_a.sa_project_id = "  Proj-Alpha ".into();

    let mut sa_explicit_dup = make_acc("sa-2", true);
    sa_explicit_dup.auth_type = GoogleAuthType::ServiceAccount;
    sa_explicit_dup.sa_project_id = "proj-alpha".into();

    let mut sa_inferred = make_acc("sa-3", true);
    sa_inferred.auth_type = GoogleAuthType::ServiceAccount;
    sa_inferred.email = "worker@Proj-Beta.iam.gserviceaccount.com".into();

    let mut sa_fallback = make_acc("sa-4", true);
    sa_fallback.auth_type = GoogleAuthType::ServiceAccount;
    sa_fallback.email = "custom@example.com".into();

    let mut sa_disabled = make_acc("sa-disabled", true);
    sa_disabled.auth_type = GoogleAuthType::ServiceAccount;
    sa_disabled.enabled = false;
    sa_disabled.sa_project_id = "proj-disabled".into();

    let mut oauth_a = make_acc("oa-1", true);
    oauth_a.client_id = " client-1 ".into();

    let mut oauth_dup = make_acc("oa-2", true);
    oauth_dup.client_id = "client-1".into();

    let mut oauth_empty_cid = make_acc("oa-3", true);
    oauth_empty_cid.client_id = "   ".into();

    let accounts = vec![
        sa_explicit_a,
        sa_explicit_dup,
        sa_inferred,
        sa_fallback,
        sa_disabled,
        oauth_a,
        oauth_dup,
        oauth_empty_cid,
    ];
    // Distinct projects: gcp:proj-alpha, gcp:proj-beta, sa:sa-4, oauth:client-1, oauth:oa-3.
    assert_eq!(count_distinct_projects(&accounts), 5);

    // Hard caps and zero-argument clamping.
    assert_eq!(hard_tree_stream_cap(0), 36);
    assert_eq!(hard_tree_stream_cap(1), 36);
    assert_eq!(hard_tree_stream_cap(2), 512);
    assert_eq!(hard_meta_download_stream_cap(0), 48);
    assert_eq!(hard_meta_download_stream_cap(1), 48);
    assert_eq!(hard_meta_download_stream_cap(2), 320);
    assert_eq!(hard_cloud_write_stream_cap(0), 8);
    assert_eq!(hard_cloud_write_stream_cap(1), 8);
    assert_eq!(hard_cloud_write_stream_cap(2), 16);

    assert_eq!(recommended_tree_stream_cap(0, 0), 16);
    assert_eq!(recommended_meta_download_stream_cap(0, 0), 24);
    assert_eq!(recommended_cloud_write_stream_cap(0), 6);

    // Override clamping for auto_meta_download_streams and auto_cloud_write_streams.
    assert_eq!(auto_meta_download_streams(1, 1, 4), 4);
    assert_eq!(auto_meta_download_streams(1, 1, 999), 16);
    assert_eq!(auto_meta_download_streams(12, 1, 20), 20);
    assert_eq!(auto_cloud_write_streams(1, 2), 2);
    assert_eq!(auto_cloud_write_streams(1, 99), 4);
    assert_eq!(auto_cloud_write_streams(5, 3), 3);
}

#[test]
fn test_ramp_up_calibrator_edge_cases_and_finalize_branches() {
    // Sub-threshold window duration returns KeepMeasuring without advancing state.
    let mut cal = RampUpCalibrator::new(16);
    assert_eq!(
        cal.evaluate_window(10_000, 10, 0.05, 0),
        RampDecision::KeepMeasuring
    );
    assert_eq!(cal.windows_seen, 0);

    // Starting already at max_avail locks immediately on the first window.
    let mut at_cap = RampUpCalibrator::new_with_start(16, 16);
    assert_eq!(
        at_cap.evaluate_window(5_000, 10, 4.0, 0),
        RampDecision::PlateauLock(16)
    );
    assert!(at_cap.locked);
    assert_eq!(
        at_cap.evaluate_window(10_000, 10, 4.0, 0),
        RampDecision::KeepMeasuring
    );

    // Low page density (< 200 nodes/page) counts as stalled even when nps rises,
    // and a healthy gain window resets the stall counter.
    let mut density_cal = RampUpCalibrator::new_with_start(4, 16);
    assert_eq!(
        density_cal.evaluate_window(1_000, 4, 4.0, 0),
        RampDecision::ScaleUp(8)
    );
    assert_eq!(
        density_cal.evaluate_window(1_500, 10, 4.0, 0),
        RampDecision::KeepMeasuring
    );
    assert_eq!(density_cal.stalled_windows, 1);
    assert_eq!(
        density_cal.evaluate_window(2_400, 8, 4.0, 0),
        RampDecision::ScaleUp(12)
    );
    assert_eq!(density_cal.stalled_windows, 0);

    // Absolute 6-hit rate-limit threshold triggers BackoffAndLock even below 3% error rate.
    let mut rl_abs = RampUpCalibrator::new_with_start(16, 200);
    assert_eq!(
        rl_abs.evaluate_window(100_000, 200, 4.0, 2),
        RampDecision::ScaleUp(32)
    );
    assert_eq!(
        rl_abs.evaluate_window(150_000, 300, 4.0, 6),
        RampDecision::BackoffAndLock(16)
    );

    // Fast drive with windows_seen == 0 uses recommended_workers_for_nodes clamped to reached/cap.
    let unmeasured = RampUpCalibrator::new_with_start(16, 64);
    assert_eq!(unmeasured.finalize_calibration(15_000, 3.0), (8, true));
    assert_eq!(unmeasured.finalize_locked_workers(15_000), 8);
    assert_eq!(unmeasured.finalize_calibration(0, 3.0), (16, true));
    assert_eq!(unmeasured.finalize_calibration(200_000, 12.0), (16, false));

    // Reached >= cap finalizes directly at cap even without being locked yet.
    let mut reached_cap = RampUpCalibrator::new_with_start(8, 12);
    assert_eq!(
        reached_cap.evaluate_window(4_000, 8, 4.0, 0),
        RampDecision::ScaleUp(12)
    );
    assert_eq!(reached_cap.finalize_calibration(50_000, 15.0), (12, true));
}

#[test]
fn test_pool_error_kind_labels_and_classification_edge_cases() {
    assert_eq!(PoolErrorKind::RateLimited.as_metric_label(), "rate_limited");
    assert_eq!(PoolErrorKind::DailyQuota.as_metric_label(), "daily_quota");
    assert_eq!(
        PoolErrorKind::DownloadQuota.as_metric_label(),
        "download_quota"
    );
    assert_eq!(PoolErrorKind::AuthDead.as_metric_label(), "auth_dead");
    assert_eq!(PoolErrorKind::DriveDenied.as_metric_label(), "drive_denied");
    assert_eq!(PoolErrorKind::WriteDenied.as_metric_label(), "write_denied");
    assert_eq!(PoolErrorKind::NotFound.as_metric_label(), "not_found");
    assert_eq!(PoolErrorKind::Transient.as_metric_label(), "transient");
    assert_eq!(PoolErrorKind::Fatal.as_metric_label(), "fatal");

    // AuthDead takes precedence over other patterns.
    assert_eq!(
        classify_error("令牌刷新失败 (HTTP 400): invalid_grant"),
        PoolErrorKind::AuthDead
    );
    assert_eq!(
        classify_error("token refresh failed (401 Unauthorized)"),
        PoolErrorKind::AuthDead
    );
    assert_eq!(
        classify_error("downloadQuotaExceeded with rateLimitExceeded"),
        PoolErrorKind::DownloadQuota
    );
    assert_eq!(
        classify_error("dailyLimitExceeded with HTTP 429"),
        PoolErrorKind::DailyQuota
    );

    // 404 / teamDriveFileNotFound classification across read, drive-scoped, and write contexts.
    assert_eq!(
        classify_error("teamDriveFileNotFound"),
        PoolErrorKind::NotFound
    );
    assert_eq!(
        classify_drive_scoped_error("teamDriveFileNotFound"),
        PoolErrorKind::DriveDenied
    );
    assert_eq!(
        classify_error_for_op("teamDriveFileNotFound", true),
        PoolErrorKind::Fatal
    );
    assert_eq!(
        classify_error_for_op("insufficientFilePermissions", false),
        PoolErrorKind::DriveDenied
    );
    assert_eq!(
        classify_error_for_op("insufficientFilePermissions", true),
        PoolErrorKind::WriteDenied
    );

    // Transient network / Chinese streaming errors vs uncategorized fatal errors.
    assert_eq!(
        classify_error("连接重置 by remote"),
        PoolErrorKind::Transient
    );
    assert_eq!(classify_error("broken pipe"), PoolErrorKind::Transient);
    assert_eq!(
        classify_error("unexpected schema mismatch"),
        PoolErrorKind::Fatal
    );
}

#[test]
fn test_pool_health_guard_record_snapshots_and_cooling_error() {
    let hub = GoogleDriveHub::new("", 50.0).unwrap();
    let pool = hub.pool();

    type HookEvent = (String, String, PoolErrorKind, usize);
    let hook_events: Arc<Mutex<Vec<HookEvent>>> = Arc::new(Mutex::new(Vec::new()));
    let hook_sink = hook_events.clone();
    hub.set_pool_error_hook(Some(Arc::new(move |acc_id, drive_id, kind, msg| {
        hook_sink
            .lock()
            .push((acc_id, drive_id, kind, msg.chars().count()));
    })));

    // Dropping an uncompleted AccountCallGuard decrements inflight without counting as a request.
    {
        let _aborted_guard = pool.begin_account_call("acc-guard");
        let snap = pool.get_account_health_snapshots(&[make_acc("acc-guard", false)]);
        assert_eq!(snap[0].inflight, 1);
    }
    let after_drop = pool.get_account_health_snapshots(&[make_acc("acc-guard", false)]);
    assert_eq!(after_drop[0].inflight, 0);
    assert_eq!(after_drop[0].total_requests, 0);
    assert_eq!(after_drop[0].total_errors, 0);

    // mark_error_with_streak(false) counts total_errors without bumping consecutive_failures.
    pool.begin_account_call("acc-guard")
        .mark_error_with_streak(false);
    let after_non_streak = pool.get_account_health_snapshots(&[make_acc("acc-guard", false)]);
    assert_eq!(after_non_streak[0].total_errors, 1);
    assert_eq!(after_non_streak[0].consecutive_failures, 0);

    // Transient errors only set a 30s cooldown once consecutive_failures >= 3.
    pool.begin_account_call("acc-transient").mark_error();
    pool.record_pool_error("acc-transient", "d1", PoolErrorKind::Transient, 5, "err1");
    assert!(!pool.is_account_cooling("acc-transient"));
    pool.begin_account_call("acc-transient").mark_error();
    pool.record_pool_error("acc-transient", "d1", PoolErrorKind::Transient, 5, "err2");
    assert!(!pool.is_account_cooling("acc-transient"));
    pool.begin_account_call("acc-transient").mark_error();
    pool.record_pool_error("acc-transient", "d1", PoolErrorKind::Transient, 5, "err3");
    assert!(pool.is_account_cooling("acc-transient"));

    // DailyQuota sets 3600s cooldown and triggers pool_error_hook.
    pool.record_pool_error("acc-daily", "d1", PoolErrorKind::DailyQuota, 10, "quota");
    let daily_snap = pool.get_account_health_snapshots(&[make_acc("acc-daily", false)]);
    assert_eq!(daily_snap[0].status, "cooling");
    assert!(daily_snap[0].cooldown_remaining_secs >= 3590);

    // AuthDead evicts cached token, truncates dead_reason to 180 chars, and triggers pool_error_hook.
    hub.auth().seed_access_token("acc-dead", "cached-tok");
    let long_err = "x".repeat(240);
    pool.record_pool_error("acc-dead", "d1", PoolErrorKind::AuthDead, 10, &long_err);
    assert!(!hub.inner.tokens.read().contains_key("acc-dead"));
    let dead_snap = pool.get_account_health_snapshots(&[make_acc("acc-dead", false)]);
    assert_eq!(dead_snap[0].status, "dead");
    assert_eq!(dead_snap[0].dead_reason.as_deref().unwrap().len(), 180);

    // DownloadQuota clamps cooldown_base_secs to >= 5 and doubles it.
    pool.record_pool_error("acc-dl", "d1", PoolErrorKind::DownloadQuota, 1, "dl-quota");
    let dl_snap = pool.get_account_health_snapshots(&[make_acc("acc-dl", false)]);
    assert_eq!(dl_snap[0].status, "cooling");
    assert!(dl_snap[0].cooldown_remaining_secs >= 9 && dl_snap[0].cooldown_remaining_secs <= 10);

    // DriveDenied + WriteDenied + clear_drive_denial (clear_write=false vs true) + snapshot status precedence.
    pool.record_pool_error(
        "acc-denied",
        "drive-b",
        PoolErrorKind::DriveDenied,
        5,
        "403",
    );
    pool.record_pool_error(
        "acc-denied",
        "drive-a",
        PoolErrorKind::DriveDenied,
        5,
        "403",
    );
    pool.record_pool_error(
        "acc-denied",
        "drive-a",
        PoolErrorKind::WriteDenied,
        5,
        "403",
    );
    let restricted_snap = pool.get_account_health_snapshots(&[make_acc("acc-denied", false)]);
    assert_eq!(restricted_snap[0].status, "restricted");
    assert_eq!(restricted_snap[0].denied_drives, vec!["drive-a", "drive-b"]);
    assert_eq!(restricted_snap[0].write_denied_drives, vec!["drive-a"]);

    pool.clear_drive_denial("acc-denied", "", true);
    pool.clear_drive_denial("acc-denied", "drive-a", false);
    let partial_clear = pool.get_account_health_snapshots(&[make_acc("acc-denied", false)]);
    assert_eq!(partial_clear[0].denied_drives, vec!["drive-b"]);
    assert_eq!(partial_clear[0].write_denied_drives, vec!["drive-a"]);
    pool.clear_drive_denial("acc-denied", "drive-a", true);
    let full_clear = pool.get_account_health_snapshots(&[make_acc("acc-denied", false)]);
    assert!(full_clear[0].write_denied_drives.is_empty());

    // Disabled account status takes precedence over dead/cooling/restricted.
    let mut disabled_acc = make_acc("acc-dead", false);
    disabled_acc.enabled = false;
    let disabled_snap = pool.get_account_health_snapshots(&[disabled_acc]);
    assert_eq!(disabled_snap[0].status, "disabled");

    // Verify pool_error_hook was called for DailyQuota and AuthDead (with 180-char truncation).
    let events = hook_events.lock();
    assert_eq!(events.len(), 2);
    assert_eq!(events[0].2, PoolErrorKind::DailyQuota);
    assert_eq!(events[1].2, PoolErrorKind::AuthDead);
    assert_eq!(events[1].3, 180);

    // format_all_cooling_error floors sub-second durations to 1 second.
    assert!(format_all_cooling_error(Duration::from_millis(200))
        .to_string()
        .contains("预计 1 秒后恢复"));
    assert!(format_all_cooling_error(Duration::from_secs(12))
        .to_string()
        .contains("预计 12 秒后恢复"));
}

#[test]
fn test_oauth_scopes_and_authorize_url_builders() {
    assert_eq!(
        oauth_scope_for_mode("readwrite"),
        "https://www.googleapis.com/auth/drive"
    );
    assert!(oauth_scope_for_mode("gcp_sa_builder").contains("cloud-platform"));
    assert!(oauth_scope_for_mode("org_group_admin").contains("admin.directory.group"));
    assert!(oauth_scope_for_mode("full_admin_all").contains("cloud-identity.groups"));
    assert_eq!(
        oauth_scope_for_mode("unknown-mode"),
        "https://www.googleapis.com/auth/drive.readonly"
    );

    // Custom scopes split whitespace, deduplicate case-insensitively, and append userinfo.email.
    let resolved = resolve_oauth_scopes(
        "readonly",
        &[
            " https://www.googleapis.com/auth/drive  https://www.googleapis.com/auth/DRIVE ".into(),
            "https://www.googleapis.com/auth/cloud-platform".into(),
        ],
    );
    assert_eq!(
        resolved,
        "https://www.googleapis.com/auth/drive https://www.googleapis.com/auth/cloud-platform https://www.googleapis.com/auth/userinfo.email"
    );

    // Existing userinfo.email (any case) is not duplicated.
    let with_email = resolve_oauth_scopes(
        "readonly",
        &["https://www.googleapis.com/auth/USERINFO.EMAIL".into()],
    );
    assert_eq!(with_email, "https://www.googleapis.com/auth/USERINFO.EMAIL");

    // Empty/whitespace custom scopes fall back to scope_mode.
    assert_eq!(
        resolve_oauth_scopes("readwrite", &["   ".into()]),
        "https://www.googleapis.com/auth/drive"
    );

    let basic_url = build_oauth_authorize_url(
        " cid-1 ",
        " http://localhost:8080/cb ",
        "readwrite",
        "state-xyz",
    )
    .unwrap();
    let parsed_basic = url::Url::parse(&basic_url).unwrap();
    let basic_params: HashMap<String, String> = parsed_basic
        .query_pairs()
        .map(|(k, v)| (k.into_owned(), v.into_owned()))
        .collect();
    assert_eq!(basic_params.get("client_id").unwrap(), "cid-1");
    assert_eq!(
        basic_params.get("redirect_uri").unwrap(),
        "http://localhost:8080/cb"
    );
    assert_eq!(basic_params.get("response_type").unwrap(), "code");
    assert_eq!(basic_params.get("access_type").unwrap(), "offline");
    assert_eq!(basic_params.get("prompt").unwrap(), "consent");
    assert_eq!(basic_params.get("state").unwrap(), "state-xyz");
    assert!(!basic_params.contains_key("login_hint"));

    let opts_url = build_oauth_authorize_url_with_options(
        "cid-2",
        "http://localhost/cb",
        "readonly",
        &["https://www.googleapis.com/auth/drive".into()],
        " admin@example.com ",
        "st-2",
    )
    .unwrap();
    let parsed_opts = url::Url::parse(&opts_url).unwrap();
    let opts_params: HashMap<String, String> = parsed_opts
        .query_pairs()
        .map(|(k, v)| (k.into_owned(), v.into_owned()))
        .collect();
    assert_eq!(opts_params.get("login_hint").unwrap(), "admin@example.com");
    assert!(opts_params.get("scope").unwrap().contains("userinfo.email"));
}

#[tokio::test]
async fn test_http_error_summary_pacing_body_format_and_abort_ctx() {
    assert_eq!(extract_google_api_error_summary("   "), None);
    assert_eq!(extract_google_api_error_summary("<html>502</html>"), None);
    assert_eq!(extract_google_api_error_summary("{broken json"), None);
    assert_eq!(
        extract_google_api_error_summary("plain   error\nwith\tspaces"),
        Some("plain error with spaces".to_string())
    );
    assert_eq!(
        extract_google_api_error_summary(
            r#"{"error":{"errors":[{"reason":"rateLimitExceeded"}],"message":"User rate limit exceeded"}}"#
        ),
        Some("User rate limit exceeded (rateLimitExceeded)".to_string())
    );
    // When message already contains reason, reason is not appended redundantly.
    assert_eq!(
        extract_google_api_error_summary(
            r#"{"error":{"status":"PERMISSION_DENIED","message":"PERMISSION_DENIED on drive"}}"#
        ),
        Some("PERMISSION_DENIED on drive".to_string())
    );
    assert_eq!(
        extract_google_api_error_summary(
            r#"{"error":"invalid_grant","error_description":"Token has been expired or revoked."}"#
        ),
        Some("Token has been expired or revoked. (invalid_grant)".to_string())
    );
    assert_eq!(
        extract_google_api_error_summary(r#"{"error":{"status":"UNAVAILABLE"}}"#),
        Some("UNAVAILABLE".to_string())
    );

    // Rate-limit delay selects max(local_backoff, retry_after).
    assert_eq!(
        compute_rate_limit_delay(Duration::from_secs(3), None),
        Duration::from_secs(3)
    );
    assert_eq!(
        compute_rate_limit_delay(Duration::from_secs(3), Some(Duration::from_secs(1))),
        Duration::from_secs(3)
    );
    assert_eq!(
        compute_rate_limit_delay(Duration::from_secs(3), Some(Duration::from_secs(10))),
        Duration::from_secs(10)
    );

    assert!(BoundedBodyError::format_too_large(1024, Some(2048)).contains("2048"));
    assert!(BoundedBodyError::format_too_large(1024, None).contains("1024"));

    // RequestAbortCtx inactive, precedence, zero-sleep, and notify wakeup.
    let inactive = RequestAbortCtx::default();
    assert!(!inactive.is_active());
    assert_eq!(inactive.check_aborted(), None);
    assert_eq!(inactive.sleep_interruptible(Duration::ZERO).await, None);

    let ctrl = crate::job_control::JobControl::new();
    let done_flag = AtomicBool::new(true);
    let both = RequestAbortCtx::new(Some(&ctrl), Some(&done_flag), None);
    assert!(both.is_active());
    assert_eq!(both.check_aborted(), Some(AbortReason::PeerAborted));
    ctrl.cancel();
    assert_eq!(both.check_aborted(), Some(AbortReason::UserCancelled));

    let ctrl2 = crate::job_control::JobControl::new();
    let peer_flag = Arc::new(AtomicBool::new(false));
    let peer_notify = Arc::new(tokio::sync::Notify::new());
    let peer_ctx = RequestAbortCtx::new(Some(&ctrl2), Some(&peer_flag), Some(&peer_notify));
    let fut = peer_ctx.sleep_interruptible(Duration::from_secs(10));
    tokio::pin!(fut);
    assert!(
        tokio::time::timeout(Duration::from_millis(15), &mut fut)
            .await
            .is_err(),
        "sleep_interruptible must remain parked before peer abort is signalled"
    );
    peer_flag.store(true, Ordering::SeqCst);
    peer_notify.notify_one();
    assert_eq!(
        tokio::time::timeout(Duration::from_secs(2), fut)
            .await
            .expect("peer abort wakeup must resolve promptly"),
        Some(AbortReason::PeerAborted)
    );
}

#[test]
fn test_parse_file_json_and_classify_drive_capabilities() {
    assert!(parse_file_json(&json!({ "name": "no-id" }), "root").is_none());
    assert!(parse_file_json(&json!({ "id": "no-name" }), "root").is_none());

    // Regular file with string size, RFC3339 modifiedTime, and default "root" parent.
    let file = parse_file_json(
        &json!({
            "id": "f1",
            "name": "movie.mkv",
            "mimeType": "video/x-matroska",
            "size": "1048576",
            "md5Checksum": "deadbeef",
            "modifiedTime": "2025-01-02T03:04:05Z"
        }),
        "root",
    )
    .unwrap();
    assert!(!file.is_dir);
    assert_eq!(file.parent_id, "root");
    assert_eq!(file.size, 1_048_576);
    assert_eq!(file.md5_checksum, "deadbeef");
    assert!(file.modified_time > 0);

    // Shortcut to folder adopts target mime type and sets is_dir=true; shared drive defaults empty parent.
    let shortcut = parse_file_json(
        &json!({
            "id": "sc1",
            "name": "linked-folder",
            "mimeType": "application/vnd.google-apps.shortcut",
            "size": 42,
            "modifiedTime": "not-a-timestamp",
            "shortcutDetails": {
                "targetId": "target-dir",
                "targetMimeType": "application/vnd.google-apps.folder"
            }
        }),
        "0APC_SHARED",
    )
    .unwrap();
    assert!(shortcut.is_dir);
    assert_eq!(shortcut.mime_type, "application/vnd.google-apps.folder");
    assert_eq!(shortcut.shortcut_target_id, "target-dir");
    assert_eq!(shortcut.parent_id, "");
    assert_eq!(shortcut.size, 42);
    assert_eq!(shortcut.modified_time, 0);

    // Team drive capability roles.
    assert_eq!(
        classify_drive_capabilities(&json!({ "canManageMembers": true }), true),
        ("manager".to_string(), true, true, true)
    );
    assert_eq!(
        classify_drive_capabilities(&json!({ "canMoveChildrenWithinDrive": true }), true),
        ("content_manager".to_string(), true, true, true)
    );
    assert_eq!(
        classify_drive_capabilities(&json!({ "canAddChildren": true }), true),
        ("contributor".to_string(), true, true, false)
    );
    assert_eq!(
        classify_drive_capabilities(&json!({ "canComment": true }), true),
        ("commenter".to_string(), true, false, false)
    );
    assert_eq!(
        classify_drive_capabilities(&json!({}), true),
        ("viewer".to_string(), true, false, false)
    );

    // Personal drive capability roles.
    assert_eq!(
        classify_drive_capabilities(&json!({ "canEdit": true }), false),
        ("manager".to_string(), true, true, true)
    );
    assert_eq!(
        classify_drive_capabilities(&json!({ "canAddChildren": true }), false),
        ("contributor".to_string(), true, true, false)
    );
    assert_eq!(
        classify_drive_capabilities(&json!({ "canComment": true }), false),
        ("commenter".to_string(), true, false, false)
    );
    assert_eq!(
        classify_drive_capabilities(&json!({}), false),
        ("viewer".to_string(), true, false, false)
    );
}

#[tokio::test]
async fn test_incremental_changes_cursor_overflow_and_fetch_file_node_guards() {
    let page_hits = Arc::new(AtomicUsize::new(0));
    let page_hits_clone = page_hits.clone();

    let app = Router::new()
        .route(
            "/drive/v3/changes",
            get(move || {
                let hits = page_hits_clone.clone();
                async move {
                    let n = hits.fetch_add(1, Ordering::SeqCst) + 1;
                    if n == 1 {
                        Json(json!({
                            "nextPageToken": "tok-2",
                            "changes": [
                                {
                                    "fileId": "f-keep",
                                    "removed": false,
                                    "file": {
                                        "id": "f-keep",
                                        "driveId": "0APC_SHARED",
                                        "name": "video.mkv",
                                        "mimeType": "video/x-matroska",
                                        "parents": ["0APC_SHARED"]
                                    }
                                },
                                {
                                    "fileId": "f-other-drive",
                                    "removed": false,
                                    "file": {
                                        "id": "f-other-drive",
                                        "driveId": "0APC_OTHER",
                                        "name": "ignored.mkv",
                                        "mimeType": "video/x-matroska"
                                    }
                                },
                                {
                                    "fileId": "f-trashed",
                                    "removed": false,
                                    "file": {
                                        "id": "f-trashed",
                                        "driveId": "0APC_SHARED",
                                        "name": "old.mkv",
                                        "trashed": true
                                    }
                                }
                            ]
                        }))
                    } else {
                        Json(json!({
                            "newStartPageToken": "tok-final",
                            "changes": [
                                {
                                    "fileId": "f-removed",
                                    "removed": true
                                }
                            ]
                        }))
                    }
                }
            }),
        )
        .route(
            "/drive/v3/files/trashed-id",
            get(|| async {
                Json(json!({
                    "id": "trashed-id",
                    "name": "gone.mkv",
                    "trashed": true
                }))
            }),
        )
        .route(
            "/drive/v3/files/wrong-drive-id",
            get(|| async {
                Json(json!({
                    "id": "wrong-drive-id",
                    "driveId": "0APC_OTHER",
                    "name": "elsewhere.mkv"
                }))
            }),
        )
        .route(
            "/drive/v3/files/missing-id",
            get(|| async { (axum::http::StatusCode::NOT_FOUND, "notFound") }),
        );

    let base = spawn_axum_mock_server(app).await;
    let hub = GoogleDriveHub::new_with_base_urls("", 200.0, &base, &base).unwrap();
    let acc = make_acc("changes-acc", true);
    hub.auth().seed_access_token(&acc.id, "seed-tok");

    // Empty start_page_token fails fast without issuing an HTTP request.
    let empty_err = hub
        .drive()
        .fetch_incremental_changes(&acc, "0APC_SHARED", true, "   ")
        .await
        .unwrap_err();
    assert!(empty_err.to_string().contains("变更游标"));
    assert_eq!(page_hits.load(Ordering::SeqCst), 0);

    // Multi-page incremental fetch filters out cross-drive items and records removed/trashed entries.
    let mut progress_pages = Vec::new();
    let (new_tok, entries) = hub
        .drive()
        .fetch_incremental_changes_with_progress(
            &acc,
            "0APC_SHARED",
            true,
            "tok-1",
            Some(5),
            |p, count| progress_pages.push((p, count)),
        )
        .await
        .unwrap();
    assert_eq!(new_tok, "tok-final");
    assert_eq!(progress_pages, vec![(1, 2), (2, 3)]);
    assert_eq!(entries.len(), 3);
    assert_eq!(entries[0].file_id, "f-keep");
    assert!(!entries[0].removed_or_trashed);
    assert!(entries[0].node.is_some());
    assert_eq!(entries[1].file_id, "f-trashed");
    assert!(entries[1].removed_or_trashed);
    assert!(entries[1].node.is_none());
    assert_eq!(entries[2].file_id, "f-removed");
    assert!(entries[2].removed_or_trashed);

    // Reset counter so page 1 returns nextPageToken again and verify max_pages overflow guard.
    page_hits.store(0, Ordering::SeqCst);
    let overflow_err = hub
        .drive()
        .fetch_incremental_changes_with_progress(
            &acc,
            "0APC_SHARED",
            true,
            "tok-1",
            Some(1),
            |_, _| {},
        )
        .await
        .unwrap_err();
    assert!(overflow_err
        .to_string()
        .contains("INCREMENTAL_BACKLOG_OVERFLOW"));

    // fetch_file_node_by_id fast-paths and Ok(None) filters (empty, self, trashed, wrong-drive, 404).
    assert!(hub
        .drive()
        .fetch_file_node_by_id(&acc, "0APC_SHARED", true, "  ")
        .await
        .unwrap()
        .is_none());
    assert!(hub
        .drive()
        .fetch_file_node_by_id(&acc, "0APC_SHARED", true, "0APC_SHARED")
        .await
        .unwrap()
        .is_none());
    assert!(hub
        .drive()
        .fetch_file_node_by_id(&acc, "0APC_SHARED", true, "trashed-id")
        .await
        .unwrap()
        .is_none());
    assert!(hub
        .drive()
        .fetch_file_node_by_id(&acc, "0APC_SHARED", true, "wrong-drive-id")
        .await
        .unwrap()
        .is_none());
    assert!(hub
        .drive()
        .fetch_file_node_by_id(&acc, "0APC_SHARED", true, "missing-id")
        .await
        .unwrap()
        .is_none());
}
