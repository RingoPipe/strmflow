use super::helpers::*;
use crate::gdrive::*;
use serde_json::json;
use std::sync::atomic::AtomicUsize;

#[tokio::test]
async fn test_rate_slot_wait_cancellable_by_control_and_done_flag() {
    let hub = GoogleDriveHub::new("", 0.2).unwrap();

    // 1. Interruptible by JobControl::cancel()
    let mut acc1 = make_acc("rate-acc-1", true);
    acc1.qps_limit = Some(0.2); // 5s interval between slots
    assert!(hub
        .inner
        .acquire_rate_slot_for_controlled(&acc1, None)
        .await
        .is_ok());

    let ctrl = Arc::new(crate::job_control::JobControl::new());
    let ctrl_trigger = ctrl.clone();
    tokio::spawn(async move {
        tokio::time::sleep(Duration::from_millis(30)).await;
        ctrl_trigger.cancel();
    });
    let started = Instant::now();
    let res = hub
        .inner
        .acquire_rate_slot_for_controlled(&acc1, Some(RequestAbortCtx::from_control(Some(&ctrl))))
        .await;
    assert_eq!(res, Err(AbortReason::UserCancelled));
    assert!(
        started.elapsed() < Duration::from_secs(2),
        "rate-slot wait should abort promptly on JobControl::cancel()"
    );

    // 2. Interruptible by done_flag + done_notify
    let mut acc2 = make_acc("rate-acc-2", true);
    acc2.qps_limit = Some(0.2);
    assert!(hub
        .inner
        .acquire_rate_slot_for_controlled(&acc2, None)
        .await
        .is_ok());

    let done_flag = Arc::new(AtomicBool::new(false));
    let done_notify = Arc::new(tokio::sync::Notify::new());
    let df_trigger = done_flag.clone();
    let dn_trigger = done_notify.clone();
    tokio::spawn(async move {
        tokio::time::sleep(Duration::from_millis(15)).await;
        df_trigger.store(true, Ordering::SeqCst);
        dn_trigger.notify_one();
    });
    let started2 = Instant::now();
    let res2 = hub
        .inner
        .acquire_rate_slot_for_controlled(
            &acc2,
            Some(RequestAbortCtx::new(
                None,
                Some(&done_flag),
                Some(&done_notify),
            )),
        )
        .await;
    assert_eq!(res2, Err(AbortReason::PeerAborted));
    assert!(
        started2.elapsed() < Duration::from_secs(2),
        "rate-slot wait should abort promptly on done_flag"
    );
}

#[tokio::test]
async fn test_rate_slot_zero_poisoning_after_concurrent_cancel_and_done_flag() {
    let hub = GoogleDriveHub::new("", 0.2).unwrap();

    // Verify 36 cancelled waiters at 0.2 QPS (5s interval) leave at most one interval delay.
    let mut acc_slow = make_acc("rate-no-poison-slow", true);
    acc_slow.qps_limit = Some(0.2);
    let first_done = Instant::now();
    assert!(hub
        .inner
        .acquire_rate_slot_for_controlled(&acc_slow, None)
        .await
        .is_ok());

    let ctrl = Arc::new(crate::job_control::JobControl::new());
    let mut handles = Vec::with_capacity(36);
    for _ in 0..36 {
        let hub = hub.clone();
        let acc = acc_slow.clone();
        let ctrl = ctrl.clone();
        handles.push(tokio::spawn(async move {
            hub.inner
                .acquire_rate_slot_for_controlled(
                    &acc,
                    Some(RequestAbortCtx::from_control(Some(&ctrl))),
                )
                .await
        }));
    }

    tokio::time::sleep(Duration::from_millis(40)).await;
    let cancel_started = Instant::now();
    ctrl.cancel();
    for h in handles {
        let res = h.await.expect("waiter task should not panic");
        assert_eq!(res, Err(AbortReason::UserCancelled));
    }
    assert!(
        cancel_started.elapsed() < Duration::from_secs(2),
        "all 36 waiters should abort promptly on JobControl::cancel()"
    );

    let pacer = hub
        .inner
        .account_slots
        .lock()
        .get(&acc_slow.id)
        .cloned()
        .expect("pacer entry should exist");
    let next_slot = *pacer.lock().await;
    assert!(
        next_slot.saturating_duration_since(first_done) <= Duration::from_millis(5300),
        "cancelled waiters must not poison next_slot beyond one 5s interval"
    );

    // Verify a follow-up caller after 16 done_flag-aborted waiters proceeds within one interval.
    let mut acc_fast = make_acc("rate-no-poison-done-flag", true);
    acc_fast.qps_limit = Some(5.0); // 200ms interval
    let fast_first_done = Instant::now();
    assert!(hub
        .inner
        .acquire_rate_slot_for_controlled(&acc_fast, None)
        .await
        .is_ok());

    let done_flag = Arc::new(AtomicBool::new(false));
    let done_notify = Arc::new(tokio::sync::Notify::new());
    let mut done_handles = Vec::with_capacity(16);
    for _ in 0..16 {
        let hub = hub.clone();
        let acc = acc_fast.clone();
        let df = done_flag.clone();
        let dn = done_notify.clone();
        done_handles.push(tokio::spawn(async move {
            hub.inner
                .acquire_rate_slot_for_controlled(
                    &acc,
                    Some(RequestAbortCtx::new(None, Some(&df), Some(&dn))),
                )
                .await
        }));
    }

    tokio::time::sleep(Duration::from_millis(30)).await;
    done_flag.store(true, Ordering::SeqCst);
    done_notify.notify_waiters();
    for h in done_handles {
        let res = h.await.expect("done_flag waiter should not panic");
        assert_eq!(res, Err(AbortReason::PeerAborted));
    }

    let fast_pacer = hub
        .inner
        .account_slots
        .lock()
        .get(&acc_fast.id)
        .cloned()
        .expect("fast pacer entry should exist");
    let fast_next_slot = *fast_pacer.lock().await;
    assert!(
        fast_next_slot.saturating_duration_since(fast_first_done) <= Duration::from_millis(500),
        "aborted done_flag waiters must not poison next_slot beyond one pacing interval"
    );

    let followup_started = Instant::now();
    assert!(hub
        .inner
        .acquire_rate_slot_for_controlled(&acc_fast, None)
        .await
        .is_ok());
    assert!(
        followup_started.elapsed() < Duration::from_secs(2),
        "follow-up caller must not wait behind 16 aborted waiters"
    );
}

#[tokio::test]
async fn test_rate_slot_zero_poisoning_after_future_drop() {
    let hub = GoogleDriveHub::new("", 0.2).unwrap();
    let mut acc = make_acc("rate-drop-acc", true);
    acc.qps_limit = Some(5.0); // 200ms interval

    assert!(hub
        .inner
        .acquire_rate_slot_for_controlled(&acc, None)
        .await
        .is_ok());
    let pacer = hub
        .inner
        .account_slots
        .lock()
        .get(&acc.id)
        .cloned()
        .expect("pacer entry should exist");
    let baseline_next_slot = *pacer.lock().await;

    // Drop 16 in-flight futures via short timeouts before they finish pacing.
    let mut drop_handles = Vec::with_capacity(16);
    for _ in 0..16 {
        let hub = hub.clone();
        let acc = acc.clone();
        drop_handles.push(tokio::spawn(async move {
            let timed = tokio::time::timeout(
                Duration::from_millis(30),
                hub.inner.acquire_rate_slot_for_controlled(&acc, None),
            )
            .await;
            assert!(timed.is_err(), "future should time out and be dropped");
        }));
    }
    for h in drop_handles {
        h.await.expect("timeout task should not panic");
    }

    let after_drop_next_slot = *pacer.lock().await;
    assert_eq!(
        after_drop_next_slot, baseline_next_slot,
        "dropping in-flight futures must not advance next_slot"
    );

    let followup_started = Instant::now();
    assert!(hub
        .inner
        .acquire_rate_slot_for_controlled(&acc, None)
        .await
        .is_ok());
    assert!(
        followup_started.elapsed() < Duration::from_secs(2),
        "follow-up caller must proceed within one pacing interval after dropped futures"
    );
}

#[tokio::test(start_paused = true)]
async fn test_rate_slot_reset_on_reconfigure_invalidate_and_health_reset() {
    // Reconfigure with higher qps_limit clears stale wait delay immediately.
    let hub = GoogleDriveHub::new("", 0.2).unwrap();
    let mut acc_reconfig = make_acc("rate-reconfig-acc", true);
    acc_reconfig.qps_limit = None; // uses hub qps_limit (5s interval at 0.2 QPS)

    assert!(hub
        .inner
        .acquire_rate_slot_for_controlled(&acc_reconfig, None)
        .await
        .is_ok());

    hub.reconfigure("", 100.0, false, &[])
        .expect("reconfigure with higher QPS should succeed");
    assert!(
        hub.inner.account_slots.lock().is_empty(),
        "reconfigure should clear cached account rate-slot pacers"
    );

    let started = tokio::time::Instant::now();
    assert!(hub
        .inner
        .acquire_rate_slot_for_controlled(&acc_reconfig, None)
        .await
        .is_ok());
    assert_eq!(
        started.elapsed(),
        Duration::ZERO,
        "reconfigure should clear stale 5s rate-slot delay immediately"
    );

    // invalidate_account_cache clears stale wait delay for the target account.
    let mut acc_invalidate = make_acc("rate-invalidate-acc", true);
    acc_invalidate.qps_limit = Some(0.2); // 5s interval
    assert!(hub
        .inner
        .acquire_rate_slot_for_controlled(&acc_invalidate, None)
        .await
        .is_ok());

    hub.invalidate_account_cache(&acc_invalidate.id);
    assert!(
        !hub.inner
            .account_slots
            .lock()
            .contains_key(&acc_invalidate.id),
        "invalidate_account_cache should remove cached pacer entry"
    );
    let started_inv = tokio::time::Instant::now();
    assert!(hub
        .inner
        .acquire_rate_slot_for_controlled(&acc_invalidate, None)
        .await
        .is_ok());
    assert_eq!(
        started_inv.elapsed(),
        Duration::ZERO,
        "invalidate_account_cache should clear stale 5s rate-slot delay"
    );

    // reset_accounts_health clears stale wait delay for listed accounts.
    let mut acc_reset = make_acc("rate-health-reset-acc", true);
    acc_reset.qps_limit = Some(0.2); // 5s interval
    assert!(hub
        .inner
        .acquire_rate_slot_for_controlled(&acc_reset, None)
        .await
        .is_ok());

    hub.reset_accounts_health(std::slice::from_ref(&acc_reset.id));
    assert!(
        !hub.inner.account_slots.lock().contains_key(&acc_reset.id),
        "reset_accounts_health should remove cached pacer entry"
    );
    let started_reset = tokio::time::Instant::now();
    assert!(hub
        .inner
        .acquire_rate_slot_for_controlled(&acc_reset, None)
        .await
        .is_ok());
    assert_eq!(
        started_reset.elapsed(),
        Duration::ZERO,
        "reset_accounts_health should clear stale 5s rate-slot delay"
    );
}

#[tokio::test]
async fn test_retry_backoff_cancellable_by_control_and_done_flag() {
    let base_url = spawn_mock_http_server(|_| {
        (
            429,
            r#"{"error":{"message":"rateLimitExceeded"}}"#.to_string(),
            0,
        )
    })
    .await;
    let url = format!("{}/drive/v3/files", base_url);

    let hub = GoogleDriveHub::new("", 50.0).unwrap();
    let mut acc = make_acc("retry-acc-1", true);
    acc.qps_limit = Some(50.0);
    hub.seed_test_access_token(&acc.id, "cached_tok");

    // 1. User cancel aborts during 429 retry backoff (>1.2s)
    let ctrl = Arc::new(crate::job_control::JobControl::new());
    let ctrl_trigger = ctrl.clone();
    tokio::spawn(async move {
        tokio::time::sleep(Duration::from_millis(40)).await;
        ctrl_trigger.cancel();
    });
    let started = Instant::now();
    let outcome = hub
        .inner
        .get_json_with_retry_controlled(
            &acc,
            &url,
            &[],
            Some(RequestAbortCtx::from_control(Some(&ctrl))),
        )
        .await
        .unwrap();
    assert!(matches!(
        outcome,
        ControlledJsonOutcome::Aborted(AbortReason::UserCancelled)
    ));
    assert!(
        started.elapsed() < Duration::from_secs(2),
        "retry backoff should abort promptly on JobControl::cancel()"
    );

    // 2. Sibling done_flag aborts during 429 retry backoff (>1.2s)
    let done_flag = Arc::new(AtomicBool::new(false));
    let done_notify = Arc::new(tokio::sync::Notify::new());
    let df_trigger = done_flag.clone();
    let dn_trigger = done_notify.clone();
    tokio::spawn(async move {
        tokio::time::sleep(Duration::from_millis(15)).await;
        df_trigger.store(true, Ordering::SeqCst);
        dn_trigger.notify_one();
    });
    let started2 = Instant::now();
    let outcome2 = hub
        .inner
        .get_json_with_retry_controlled(
            &acc,
            &url,
            &[],
            Some(RequestAbortCtx::new(
                None,
                Some(&done_flag),
                Some(&done_notify),
            )),
        )
        .await
        .unwrap();
    assert!(matches!(
        outcome2,
        ControlledJsonOutcome::Aborted(AbortReason::PeerAborted)
    ));
    assert!(
        started2.elapsed() < Duration::from_secs(2),
        "retry backoff should abort promptly on done_flag"
    );
}

#[tokio::test]
async fn test_http_retry_401_refreshes_token_across_verbs_and_stops_after_limit() {
    use axum::http::{HeaderMap, StatusCode as AxumStatus};
    use axum::routing::{get, post};

    let token_hits = Arc::new(AtomicUsize::new(0));
    let token_hits_srv = token_hits.clone();
    let api_hits = Arc::new(AtomicUsize::new(0));
    let api_hits_srv = api_hits.clone();
    let always_401_hits = Arc::new(AtomicUsize::new(0));
    let always_401_srv = always_401_hits.clone();

    let router = axum::Router::new()
        .route(
            "/token",
            post(move || {
                let c = token_hits_srv.clone();
                async move {
                    let n = c.fetch_add(1, Ordering::SeqCst) + 1;
                    (
                        AxumStatus::OK,
                        format!(r#"{{"access_token":"fresh_tok_{}"}}"#, n),
                    )
                }
            }),
        )
        .route(
            "/api/resource",
            get({
                let c = api_hits_srv.clone();
                move |headers: HeaderMap| {
                    let c = c.clone();
                    async move {
                        c.fetch_add(1, Ordering::SeqCst);
                        let auth = headers
                            .get("authorization")
                            .and_then(|v| v.to_str().ok())
                            .unwrap_or("");
                        if auth == "Bearer stale_tok" {
                            (
                                AxumStatus::UNAUTHORIZED,
                                r#"{"error":"expired"}"#.to_string(),
                            )
                        } else {
                            (
                                AxumStatus::OK,
                                format!(r#"{{"ok":true,"auth":"{}"}}"#, auth),
                            )
                        }
                    }
                }
            })
            .patch({
                let c = api_hits_srv.clone();
                move |headers: HeaderMap| {
                    let c = c.clone();
                    async move {
                        c.fetch_add(1, Ordering::SeqCst);
                        let auth = headers
                            .get("authorization")
                            .and_then(|v| v.to_str().ok())
                            .unwrap_or("");
                        if auth == "Bearer stale_tok" {
                            (
                                AxumStatus::UNAUTHORIZED,
                                r#"{"error":"expired"}"#.to_string(),
                            )
                        } else {
                            (AxumStatus::OK, r#"{"patched":true}"#.to_string())
                        }
                    }
                }
            })
            .post({
                let c = api_hits_srv.clone();
                move |headers: HeaderMap| {
                    let c = c.clone();
                    async move {
                        c.fetch_add(1, Ordering::SeqCst);
                        let auth = headers
                            .get("authorization")
                            .and_then(|v| v.to_str().ok())
                            .unwrap_or("");
                        if auth == "Bearer stale_tok" {
                            (
                                AxumStatus::UNAUTHORIZED,
                                r#"{"error":"expired"}"#.to_string(),
                            )
                        } else {
                            (AxumStatus::OK, r#"{"posted":true}"#.to_string())
                        }
                    }
                }
            })
            .delete({
                let c = api_hits_srv.clone();
                move |headers: HeaderMap| {
                    let c = c.clone();
                    async move {
                        c.fetch_add(1, Ordering::SeqCst);
                        let auth = headers
                            .get("authorization")
                            .and_then(|v| v.to_str().ok())
                            .unwrap_or("");
                        if auth == "Bearer stale_tok" {
                            (
                                AxumStatus::UNAUTHORIZED,
                                r#"{"error":"expired"}"#.to_string(),
                            )
                        } else {
                            (AxumStatus::NO_CONTENT, String::new())
                        }
                    }
                }
            }),
        )
        .route(
            "/api/always-401",
            get(move || {
                let c = always_401_srv.clone();
                async move {
                    c.fetch_add(1, Ordering::SeqCst);
                    (
                        AxumStatus::UNAUTHORIZED,
                        r#"{"error":"invalid_credentials"}"#,
                    )
                }
            }),
        );

    let base_url = spawn_axum_mock_server(router).await;
    let hub = GoogleDriveHub::new("", 100.0).unwrap();
    hub.set_test_token_uri_override(format!("{}/token", base_url));
    let acc = make_sa_account_with_token_uri("sa-401", false, String::new());
    let url = format!("{}/api/resource", base_url);

    // Seed stale token and verify GET refreshes on 401
    hub.seed_test_access_token(&acc.id, "stale_tok");
    let get_val = hub
        .inner
        .get_json_with_retry(&acc, &url, &[])
        .await
        .unwrap();
    assert_eq!(get_val["ok"], true);
    assert_eq!(get_val["auth"], "Bearer fresh_tok_1");

    // Re-seed stale token and verify PATCH (drive), POST, generic PATCH, DELETE all refresh on 401
    for op in ["patch", "post", "patch_generic", "delete"] {
        hub.seed_test_access_token(&acc.id, "stale_tok");
        match op {
            "patch" => {
                let v = hub
                    .inner
                    .patch_json_with_retry(&acc, &url, &[], &json!({"name": "x"}))
                    .await
                    .unwrap();
                assert_eq!(v["patched"], true);
            }
            "post" => {
                let v = hub
                    .inner
                    .post_json_with_retry(&acc, &url, &[], &json!({"name": "x"}))
                    .await
                    .unwrap();
                assert_eq!(v["posted"], true);
            }
            "patch_generic" => {
                let v = hub
                    .inner
                    .patch_json_generic_with_retry(&acc, &url, &[], &json!({"role": "reader"}))
                    .await
                    .unwrap();
                assert_eq!(v["patched"], true);
            }
            "delete" => {
                hub.inner
                    .delete_generic_with_retry(&acc, &url, &[])
                    .await
                    .unwrap();
            }
            _ => unreachable!(),
        }
    }
    assert_eq!(token_hits.load(Ordering::SeqCst), 5);
    assert_eq!(api_hits.load(Ordering::SeqCst), 10);

    // Persistent 401 must stop refreshing at attempt == 2 (3 total requests: attempts 0, 1, 2)
    let err = hub
        .inner
        .get_json_with_retry(&acc, &format!("{}/api/always-401", base_url), &[])
        .await
        .expect_err("persistent 401 should fail with hard error");
    assert!(err.to_string().contains("401"));
    assert_eq!(always_401_hits.load(Ordering::SeqCst), 3);
}

#[tokio::test]
async fn test_http_retry_429_and_5xx_recovery() {
    use axum::http::StatusCode as AxumStatus;
    use axum::routing::get;

    let rl_hits = Arc::new(AtomicUsize::new(0));
    let rl_hits_srv = rl_hits.clone();
    let err5xx_hits = Arc::new(AtomicUsize::new(0));
    let err5xx_srv = err5xx_hits.clone();

    let router = axum::Router::new()
        .route(
            "/rl",
            get(move || {
                let c = rl_hits_srv.clone();
                async move {
                    let n = c.fetch_add(1, Ordering::SeqCst);
                    if n == 0 {
                        (
                            AxumStatus::TOO_MANY_REQUESTS,
                            r#"{"error":{"message":"rateLimitExceeded"}}"#,
                        )
                    } else {
                        (AxumStatus::OK, r#"{"recovered":"429"}"#)
                    }
                }
            }),
        )
        .route(
            "/503",
            get(move || {
                let c = err5xx_srv.clone();
                async move {
                    let n = c.fetch_add(1, Ordering::SeqCst);
                    if n == 0 {
                        (AxumStatus::SERVICE_UNAVAILABLE, "backend unavailable")
                    } else {
                        (AxumStatus::OK, r#"{"recovered":"503"}"#)
                    }
                }
            }),
        );

    let base_url = spawn_axum_mock_server(router).await;
    let hub = GoogleDriveHub::new("", 100.0).unwrap();
    let mut acc = make_acc("retry-rec-1", false);
    acc.qps_limit = Some(100.0);
    hub.seed_test_access_token(&acc.id, "tok");

    let v429 = hub
        .inner
        .get_json_with_retry(&acc, &format!("{}/rl", base_url), &[])
        .await
        .unwrap();
    assert_eq!(v429["recovered"], "429");
    assert_eq!(rl_hits.load(Ordering::SeqCst), 2);

    let v503 = hub
        .inner
        .get_json_with_retry(&acc, &format!("{}/503", base_url), &[])
        .await
        .unwrap();
    assert_eq!(v503["recovered"], "503");
    assert_eq!(err5xx_hits.load(Ordering::SeqCst), 2);
}

#[tokio::test]
async fn test_read_only_lock_404_delete_idempotency_and_empty_json_fallback() {
    use axum::http::StatusCode as AxumStatus;
    use axum::routing::{delete, patch, post};

    let router = axum::Router::new()
        .route(
            "/not-found",
            delete(|| async { (AxumStatus::NOT_FOUND, "gone") }),
        )
        .route(
            "/empty-patch",
            patch(|| async { (AxumStatus::NO_CONTENT, "") }),
        )
        .route(
            "/non-json-post",
            post(|| async { (AxumStatus::OK, "plain text ok") }),
        )
        .route("/empty-200-post", post(|| async { (AxumStatus::OK, "") }));

    let base_url = spawn_axum_mock_server(router).await;
    let hub = GoogleDriveHub::new("", 100.0).unwrap();

    let mut ro_acc = make_acc("ro-1", true);
    ro_acc.qps_limit = Some(100.0);
    hub.seed_test_access_token(&ro_acc.id, "tok");

    // 1. patch_json_with_retry unconditionally rejects read_only_lock accounts
    let patch_err = hub
        .inner
        .patch_json_with_retry(
            &ro_acc,
            &format!("{}/empty-patch", base_url),
            &[],
            &json!({}),
        )
        .await
        .expect_err("read_only_lock must block patch_json_with_retry");
    assert!(patch_err.to_string().contains("只读保护"));
    assert!(!patch_err.to_string().contains("read_only_lock"));

    // 2. post_json_with_retry blocks Google Drive URLs when read_only_lock is true
    let drive_post_err = hub
        .inner
        .post_json_with_retry(
            &ro_acc,
            "https://www.googleapis.com/drive/v3/files",
            &[],
            &json!({}),
        )
        .await
        .expect_err("read_only_lock must block Drive POST");
    assert!(drive_post_err.to_string().contains("只读保护"));

    // Non-Drive POST is allowed even with read_only_lock, and non-empty plain-text 200 fails strictly.
    let non_json_err = hub
        .inner
        .post_json_with_retry(
            &ro_acc,
            &format!("{}/non-json-post", base_url),
            &[],
            &json!({}),
        )
        .await
        .expect_err("non-empty plain-text HTTP 200 must return an explicit JSON parse error");
    assert!(!non_json_err.to_string().contains("只读保护"));
    assert!(
        non_json_err.to_string().contains("无效 JSON 响应"),
        "unexpected non-JSON error: {}",
        non_json_err
    );

    // Genuinely empty HTTP 200 body on POST still falls back to {}.
    let empty_post_val = hub
        .inner
        .post_json_with_retry(
            &ro_acc,
            &format!("{}/empty-200-post", base_url),
            &[],
            &json!({}),
        )
        .await
        .unwrap();
    assert_eq!(empty_post_val, json!({}));

    // 4. Empty 204 body on PATCH falls back to {}
    let mut rw_acc = make_acc("rw-1", false);
    rw_acc.qps_limit = Some(100.0);
    hub.seed_test_access_token(&rw_acc.id, "tok");
    let empty_patch_val = hub
        .inner
        .patch_json_with_retry(
            &rw_acc,
            &format!("{}/empty-patch", base_url),
            &[],
            &json!({}),
        )
        .await
        .unwrap();
    assert_eq!(empty_patch_val, json!({}));

    // 5. 404 Not Found on DELETE is treated as idempotent success
    hub.inner
        .delete_generic_with_retry(&rw_acc, &format!("{}/not-found", base_url), &[])
        .await
        .expect("404 DELETE should succeed idempotently");

    // Generic PATCH and DELETE block Google Drive permission URLs when read_only_lock is true
    let drive_patch_err = hub
        .inner
        .patch_json_generic_with_retry(
            &ro_acc,
            "https://www.googleapis.com/drive/v3/files/drv1/permissions/perm1",
            &[],
            &json!({ "role": "reader" }),
        )
        .await
        .expect_err("read_only_lock must block Drive generic PATCH");
    assert!(drive_patch_err.to_string().contains("只读保护"));
    assert!(!drive_patch_err.to_string().contains("read_only_lock"));

    let drive_delete_err = hub
        .inner
        .delete_generic_with_retry(
            &ro_acc,
            "https://www.googleapis.com/drive/v3/files/drv1/permissions/perm1",
            &[],
        )
        .await
        .expect_err("read_only_lock must block Drive generic DELETE");
    assert!(drive_delete_err.to_string().contains("只读保护"));
    assert!(!drive_delete_err.to_string().contains("read_only_lock"));

    // Generic PATCH and DELETE still allow non-Drive endpoints (e.g. Org Groups / GCP IAM) when read_only_lock is true
    let ro_non_drive_patch = hub
        .inner
        .patch_json_generic_with_retry(
            &ro_acc,
            &format!("{}/empty-patch", base_url),
            &[],
            &json!({}),
        )
        .await
        .expect("read_only_lock must not block non-Drive generic PATCH");
    assert_eq!(ro_non_drive_patch, json!({}));

    hub.inner
        .delete_generic_with_retry(&ro_acc, &format!("{}/not-found", base_url), &[])
        .await
        .expect("read_only_lock must not block non-Drive generic DELETE");

    // Custom api_base_url Drive endpoints are also guarded by read_only_lock
    let custom_hub = GoogleDriveHub::new_with_base_urls("", 100.0, &base_url, &base_url).unwrap();
    custom_hub.seed_test_access_token(&ro_acc.id, "tok");
    let custom_drive_url = format!("{}/drive/v3/files/drv1/permissions/perm1", base_url);
    let custom_patch_err = custom_hub
        .inner
        .patch_json_generic_with_retry(
            &ro_acc,
            &custom_drive_url,
            &[],
            &json!({ "role": "reader" }),
        )
        .await
        .expect_err("read_only_lock must block custom base Drive generic PATCH");
    assert!(custom_patch_err.to_string().contains("只读保护"));
    assert!(!custom_patch_err.to_string().contains("read_only_lock"));

    let custom_delete_err = custom_hub
        .inner
        .delete_generic_with_retry(&ro_acc, &custom_drive_url, &[])
        .await
        .expect_err("read_only_lock must block custom base Drive generic DELETE");
    assert!(custom_delete_err.to_string().contains("只读保护"));
    assert!(!custom_delete_err.to_string().contains("read_only_lock"));
}

#[test]
fn test_format_google_api_hard_error_messages() {
    let gcp_scope = crate::gdrive::format_google_api_hard_error(
        "https://iam.googleapis.com/v1/projects/p1/serviceAccounts",
        403,
        "ACCESS_TOKEN_SCOPE_INSUFFICIENT",
    );
    assert!(gcp_scope.contains("cloud-platform"));

    let org_scope = crate::gdrive::format_google_api_hard_error(
        "https://admin.googleapis.com/admin/directory/v1/groups",
        403,
        "insufficient authentication scopes",
    );
    assert!(org_scope.contains("域名组织群组管理权限"));

    let perm_scope = crate::gdrive::format_google_api_hard_error(
        "https://www.googleapis.com/drive/v3/files/drv1/permissions",
        403,
        "ACCESS_TOKEN_SCOPE_INSUFFICIENT",
    );
    assert!(perm_scope.contains("共享盘管理员"));

    let disabled_with_link = crate::gdrive::format_google_api_hard_error(
        "https://cloudresourcemanager.googleapis.com/v1/projects",
        403,
        "SERVICE_DISABLED please enable at https://console.developers.google.com/apis/api/iam.googleapis.com/overview",
    );
    assert!(disabled_with_link
        .contains("https://console.developers.google.com/apis/api/iam.googleapis.com/overview"));

    let non_google = crate::gdrive::format_google_api_hard_error(
        "https://www.googleapis.com/drive/v3/files/drv1/permissions",
        400,
        "cannotShareTeamDriveWithNonGoogleAccounts",
    );
    assert!(non_google.contains("找不到该账号/SA"));

    let generic_drive = crate::gdrive::format_google_api_hard_error(
        "https://www.googleapis.com/drive/v3/files/abc",
        404,
        "File not found",
    );
    assert!(generic_drive.starts_with("Google Drive API 返回错误 (HTTP 404)"));

    let json_drive = crate::gdrive::format_google_api_hard_error(
        "https://www.googleapis.com/drive/v3/files/abc",
        403,
        r#"{"error":{"code":403,"message":"The user does not have sufficient permissions.","errors":[{"reason":"insufficientFilePermissions"}]}}"#,
    );
    assert!(json_drive.starts_with("Google Drive API 返回错误 (HTTP 403)"));
    assert!(json_drive.contains("insufficientFilePermissions"));
    assert!(!json_drive.contains("{\"error\""));
}

#[tokio::test]
async fn test_http_retry_429_and_5xx_exhaustion_and_unified_patch_hard_error() {
    use axum::http::StatusCode as AxumStatus;
    use axum::routing::{get, patch};

    let rl_hits = Arc::new(AtomicUsize::new(0));
    let rl_srv = rl_hits.clone();
    let err5xx_hits = Arc::new(AtomicUsize::new(0));
    let err5xx_srv = err5xx_hits.clone();
    let del_5xx_hits = Arc::new(AtomicUsize::new(0));
    let del_5xx_srv = del_5xx_hits.clone();

    let router = axum::Router::new()
        .route(
            "/always-429",
            get(move || {
                let c = rl_srv.clone();
                async move {
                    c.fetch_add(1, Ordering::SeqCst);
                    (
                        AxumStatus::TOO_MANY_REQUESTS,
                        r#"{"error":{"message":"rateLimitExceeded"}}"#,
                    )
                }
            }),
        )
        .route(
            "/always-503",
            get(move || {
                let c = err5xx_srv.clone();
                async move {
                    c.fetch_add(1, Ordering::SeqCst);
                    (AxumStatus::SERVICE_UNAVAILABLE, "unavailable")
                }
            })
            .delete(move || {
                let c = del_5xx_srv.clone();
                async move {
                    c.fetch_add(1, Ordering::SeqCst);
                    (AxumStatus::BAD_GATEWAY, "bad gateway")
                }
            }),
        )
        .route(
            "/patch-hard-err",
            patch(|| async { (AxumStatus::FORBIDDEN, "insufficientFilePermissions") }),
        );

    let base_url = spawn_axum_mock_server(router).await;
    let hub = GoogleDriveHub::new("", 500.0).unwrap();
    hub.set_test_retry_backoff_ms(1);
    let mut acc = make_acc("exh-1", false);
    acc.qps_limit = Some(500.0);
    hub.seed_test_access_token(&acc.id, "tok");

    // 1. GET 429 exhaustion after 7 attempts
    let err_429 = hub
        .inner
        .get_json_with_retry(&acc, &format!("{}/always-429", base_url), &[])
        .await
        .expect_err("persistent 429 must exhaust retries");
    assert!(err_429.to_string().contains("超过最大重试次数"));
    assert_eq!(rl_hits.load(Ordering::SeqCst), 7);

    // 2. GET 503 exhaustion after 7 attempts
    let err_503 = hub
        .inner
        .get_json_with_retry(&acc, &format!("{}/always-503", base_url), &[])
        .await
        .expect_err("persistent 503 must exhaust retries");
    assert!(err_503.to_string().contains("超过最大重试次数"));
    assert_eq!(err5xx_hits.load(Ordering::SeqCst), 7);

    // 3. DELETE 502 exhaustion after 6 attempts (generic retry cap preserved)
    let err_del = hub
        .inner
        .delete_generic_with_retry(&acc, &format!("{}/always-503", base_url), &[])
        .await
        .expect_err("persistent DELETE 502 must exhaust retries");
    assert!(err_del
        .to_string()
        .contains("Google API DELETE 超过最大重试次数"));
    assert_eq!(del_5xx_hits.load(Ordering::SeqCst), 6);

    // 4. patch_json_with_retry now uses unified format_google_api_hard_error
    let err_patch = hub
        .inner
        .patch_json_with_retry(
            &acc,
            &format!("{}/patch-hard-err", base_url),
            &[],
            &json!({"name": "x"}),
        )
        .await
        .expect_err("403 non-rate-limit PATCH should fail loudly");
    assert!(
        err_patch
            .to_string()
            .starts_with("Google Drive API 返回错误 (HTTP 403)"),
        "unexpected patch hard error format: {}",
        err_patch
    );
}

#[test]
fn test_injectable_base_urls_default_and_override() {
    let default_hub = GoogleDriveHub::new("", 10.0).unwrap();
    assert_eq!(
        default_hub.inner.api_url("/drive/v3/changes"),
        "https://www.googleapis.com/drive/v3/changes"
    );
    assert_eq!(
        default_hub.inner.oauth_url("/token"),
        "https://oauth2.googleapis.com/token"
    );

    let custom_hub = GoogleDriveHub::new_with_base_urls(
        "",
        10.0,
        "http://127.0.0.1:9999/",
        "http://127.0.0.1:8888/",
    )
    .unwrap();
    assert_eq!(
        custom_hub.inner.api_url("/drive/v3/files"),
        "http://127.0.0.1:9999/drive/v3/files"
    );
    assert_eq!(
        custom_hub.inner.oauth_url("/token"),
        "http://127.0.0.1:8888/token"
    );

    // Empty overrides fall back to production defaults.
    let fallback_hub = GoogleDriveHub::new_with_base_urls("", 10.0, "  ", "").unwrap();
    assert_eq!(
        fallback_hub.inner.api_url("/drive/v3/changes"),
        "https://www.googleapis.com/drive/v3/changes"
    );
    assert_eq!(
        fallback_hub.inner.oauth_url("/token"),
        "https://oauth2.googleapis.com/token"
    );
}

#[tokio::test]
async fn test_transport_network_error_preserves_source_and_final_attempt_401_is_auth_dead() {
    // 1. Transport error against a closed loopback port preserves reqwest::Error source chain
    //    and classifies as Transient rather than Fatal.
    let closed_listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let closed_addr = closed_listener.local_addr().unwrap();
    drop(closed_listener);

    let hub = GoogleDriveHub::new("", 50.0).unwrap();
    hub.set_test_retry_backoff_ms(1);
    let acc = make_acc("acc-net-err", true);
    hub.seed_test_access_token(&acc.id, "tok");

    let net_err = hub
        .drive()
        .download_file_stream_from_url(&acc, &format!("http://{}/file", closed_addr), "f-net")
        .await
        .expect_err("closed port must fail with transport error");
    assert!(
        net_err.source().is_some(),
        "transport error must preserve underlying reqwest::Error source"
    );
    assert!(
        net_err.chain().any(|cause| cause.is::<reqwest::Error>()),
        "error chain must retain reqwest::Error"
    );
    let formatted = format!("{:#}", net_err);
    assert_eq!(
        crate::gdrive::classify_error(&formatted),
        PoolErrorKind::Transient,
        "transport error must classify as Transient, got: {}",
        formatted
    );

    // 2. Final-attempt 401 (after 3 transient 503s) must return 401 -> AuthDead
    //    instead of continuing past the loop to "max retries exceeded" -> Fatal.
    let attempt_counter = Arc::new(AtomicUsize::new(0));
    let attempt_counter_srv = attempt_counter.clone();
    let base_url = spawn_mock_http_server(move |_| {
        let n = attempt_counter_srv.fetch_add(1, Ordering::SeqCst);
        if n < 3 {
            (503, "service unavailable".to_string(), 0)
        } else {
            (401, r#"{"error":"unauthorized"}"#.to_string(), 0)
        }
    })
    .await;

    let auth_err = hub
        .drive()
        .download_file_stream_from_url(&acc, &format!("{}/files/f-401", base_url), "f-401")
        .await
        .expect_err("final-attempt 401 must fail");
    let auth_msg = format!("{:#}", auth_err);
    assert!(
        !auth_msg.contains("超过最大重试次数"),
        "final-attempt 401 must not fall through to max retries exceeded: {}",
        auth_msg
    );
    assert_eq!(
        crate::gdrive::classify_error(&auth_msg),
        PoolErrorKind::AuthDead,
        "final-attempt 401 must classify as AuthDead, got: {}",
        auth_msg
    );
}

#[test]
fn test_gdrive_hub_enforces_outbound_policy_on_proxy_and_reconfigure() {
    // Cloud metadata proxy is blocked unconditionally even in default mode
    assert!(
        GoogleDriveHub::new_with_policy("http://169.254.169.254:80", 4.0, false, &[],).is_err()
    );
    assert!(
        GoogleDriveHub::new_with_policy("http://metadata.google.internal:80", 4.0, false, &[],)
            .is_err()
    );

    // Loopback/private proxy is blocked in strict mode unless allowlisted
    assert!(GoogleDriveHub::new_with_policy("http://127.0.0.1:7890", 4.0, true, &[],).is_err());
    assert!(GoogleDriveHub::new_with_policy("http://10.0.0.1:7890", 4.0, true, &[],).is_err());
    assert!(GoogleDriveHub::new_with_policy(
        "http://10.0.0.1:7890",
        4.0,
        true,
        &["10.0.0.1".to_string()],
    )
    .is_ok());

    // reconfigure rejects disallowed proxy URLs without mutating existing state
    let hub = GoogleDriveHub::new_with_policy("", 4.0, true, &[]).unwrap();
    assert!(hub
        .reconfigure("http://127.0.0.1:7890", 8.0, true, &[])
        .is_err());
    assert!(hub
        .reconfigure("http://169.254.169.254:80", 8.0, false, &[])
        .is_err());
    assert!(hub
        .reconfigure(
            "http://192.168.1.5:7890",
            8.0,
            true,
            &["192.168.1.5".to_string()]
        )
        .is_ok());
}

#[test]
fn test_parse_retry_after_delta_seconds_http_date_past_invalid_and_cap() {
    use crate::gdrive::http::{parse_retry_after_at, DEFAULT_MAX_RETRY_AFTER};
    use chrono::{TimeZone, Utc};

    let now = Utc.with_ymd_and_hms(2026, 6, 15, 12, 0, 0).unwrap();

    assert_eq!(
        parse_retry_after_at("0", now, DEFAULT_MAX_RETRY_AFTER),
        Some(Duration::ZERO)
    );
    assert_eq!(
        parse_retry_after_at(" 45 ", now, DEFAULT_MAX_RETRY_AFTER),
        Some(Duration::from_secs(45))
    );
    assert_eq!(
        parse_retry_after_at("999", now, DEFAULT_MAX_RETRY_AFTER),
        Some(Duration::from_secs(300))
    );
    assert_eq!(
        parse_retry_after_at("5", now, Duration::from_millis(150)),
        Some(Duration::from_millis(150))
    );

    // Future RFC 2822 / IMF-fixdate HTTP-date
    assert_eq!(
        parse_retry_after_at(
            "Mon, 15 Jun 2026 12:01:30 GMT",
            now,
            DEFAULT_MAX_RETRY_AFTER
        ),
        Some(Duration::from_secs(90))
    );
    // Future HTTP-date beyond cap is clamped
    assert_eq!(
        parse_retry_after_at(
            "Mon, 15 Jun 2026 12:20:00 GMT",
            now,
            DEFAULT_MAX_RETRY_AFTER
        ),
        Some(Duration::from_secs(300))
    );
    // Past HTTP-date clamps to zero
    assert_eq!(
        parse_retry_after_at(
            "Mon, 15 Jun 2026 11:55:00 GMT",
            now,
            DEFAULT_MAX_RETRY_AFTER
        ),
        Some(Duration::ZERO)
    );

    for invalid in ["", "   ", "-10", "not-a-date", "12.5"] {
        assert_eq!(
            parse_retry_after_at(invalid, now, DEFAULT_MAX_RETRY_AFTER),
            None,
            "expected None for invalid Retry-After header {:?}",
            invalid
        );
    }
}

#[tokio::test]
async fn test_http_retry_429_honors_retry_after_and_updates_cooldown() {
    use axum::http::{HeaderMap, HeaderValue, StatusCode as AxumStatus};
    use axum::routing::get;

    let hit_times = Arc::new(Mutex::new(Vec::<Instant>::new()));
    let hit_times_srv = hit_times.clone();

    let router = axum::Router::new().route(
        "/rl-header",
        get(move || {
            let times = hit_times_srv.clone();
            async move {
                let mut guard = times.lock();
                let idx = guard.len();
                guard.push(Instant::now());
                drop(guard);
                if idx == 0 {
                    let mut hdrs = HeaderMap::new();
                    hdrs.insert(
                        axum::http::header::RETRY_AFTER,
                        HeaderValue::from_static("5"),
                    );
                    (
                        AxumStatus::TOO_MANY_REQUESTS,
                        hdrs,
                        r#"{"error":{"message":"rateLimitExceeded"}}"#,
                    )
                } else {
                    (AxumStatus::OK, HeaderMap::new(), r#"{"ok":true}"#)
                }
            }
        }),
    );

    let base_url = spawn_axum_mock_server(router).await;
    let hub = GoogleDriveHub::new("", 100.0).unwrap();
    hub.set_test_retry_backoff_ms(5);
    hub.set_retry_after_cap(Duration::from_millis(120));

    let mut acc = make_acc("ra-http-1", false);
    acc.qps_limit = Some(100.0);
    hub.seed_test_access_token(&acc.id, "tok");

    let val = hub
        .inner
        .get_json_with_retry(&acc, &format!("{}/rl-header", base_url), &[])
        .await
        .expect("429 with Retry-After should recover on second attempt");
    assert_eq!(val["ok"], true);

    let times = hit_times.lock().clone();
    assert_eq!(times.len(), 2);
    let gap = times[1].saturating_duration_since(times[0]);
    assert!(
        gap >= Duration::from_millis(100),
        "expected retry gap >= 100ms honoring capped Retry-After, got {:?}",
        gap
    );
    assert!(
        hub.account_cooldown_until(&acc.id).is_some(),
        "429 Retry-After must update AccountRuntimeState::cooldown_until"
    );
}

#[tokio::test]
async fn test_fetch_account_email_blocks_userinfo_fallback_on_429() {
    use axum::http::StatusCode as AxumStatus;
    use axum::routing::get;

    let about_hits = Arc::new(AtomicUsize::new(0));
    let about_hits_srv = about_hits.clone();
    let userinfo_hits = Arc::new(AtomicUsize::new(0));
    let userinfo_hits_srv = userinfo_hits.clone();
    let mode_429 = Arc::new(AtomicBool::new(true));
    let mode_429_srv = mode_429.clone();

    let router = axum::Router::new()
        .route(
            "/drive/v3/about",
            get(move || {
                let hits = about_hits_srv.clone();
                let is_429 = mode_429_srv.clone();
                async move {
                    hits.fetch_add(1, Ordering::SeqCst);
                    if is_429.load(Ordering::SeqCst) {
                        (
                            AxumStatus::TOO_MANY_REQUESTS,
                            r#"{"error":{"message":"rateLimitExceeded"}}"#,
                        )
                    } else {
                        (
                            AxumStatus::FORBIDDEN,
                            r#"{"error":{"message":"ACCESS_TOKEN_SCOPE_INSUFFICIENT"}}"#,
                        )
                    }
                }
            }),
        )
        .route(
            "/oauth2/v2/userinfo",
            get(move || {
                let hits = userinfo_hits_srv.clone();
                async move {
                    hits.fetch_add(1, Ordering::SeqCst);
                    (AxumStatus::OK, r#"{"email":"fallback@example.com"}"#)
                }
            }),
        );

    let base_url = spawn_axum_mock_server(router).await;
    let hub = GoogleDriveHub::new_with_base_urls("", 100.0, &base_url, &base_url).unwrap();
    hub.set_test_retry_backoff_ms(1);

    let mut acc = make_acc("email-429-1", false);
    acc.qps_limit = Some(100.0);
    hub.seed_test_access_token(&acc.id, "tok");

    let err = hub
        .auth()
        .fetch_account_email(&acc)
        .await
        .expect_err("429 on /drive/v3/about must propagate without calling userinfo");
    assert_eq!(
        crate::gdrive::classify_error(&err.to_string()),
        PoolErrorKind::RateLimited
    );
    assert!(about_hits.load(Ordering::SeqCst) >= 1);
    assert_eq!(
        userinfo_hits.load(Ordering::SeqCst),
        0,
        "fetch_account_email must not call /oauth2/v2/userinfo after 429"
    );

    // Non-rate-limit scope failure still falls back to /oauth2/v2/userinfo
    mode_429.store(false, Ordering::SeqCst);
    let email = hub
        .auth()
        .fetch_account_email(&acc)
        .await
        .expect("non-429 scope error should fall back to userinfo");
    assert_eq!(email, "fallback@example.com");
    assert_eq!(userinfo_hits.load(Ordering::SeqCst), 1);
}

#[tokio::test]
async fn test_strict_json_ok_retries_mid_body_disconnect_and_truncated_json() {
    use tokio::io::{AsyncReadExt, AsyncWriteExt};

    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    let hits = Arc::new(AtomicUsize::new(0));
    let hits_srv = hits.clone();

    tokio::spawn(async move {
        while let Ok((mut stream, _)) = listener.accept().await {
            let hits = hits_srv.clone();
            tokio::spawn(async move {
                let mut req_buf = [0u8; 4096];
                let n = stream.read(&mut req_buf).await.unwrap_or(0);
                let req_str = String::from_utf8_lossy(&req_buf[..n]);
                let attempt = hits.fetch_add(1, Ordering::SeqCst) + 1;

                if req_str.starts_with("GET /recover ") {
                    match attempt {
                        1 => {
                            let partial = "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: 120\r\nConnection: close\r\n\r\n{\"files\":[";
                            let _ = stream.write_all(partial.as_bytes()).await;
                            let _ = stream.shutdown().await;
                        }
                        2 => {
                            let body = "{\"files\":[{\"id\":\"1";
                            let resp = format!(
                                "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{}",
                                body.len(),
                                body
                            );
                            let _ = stream.write_all(resp.as_bytes()).await;
                            let _ = stream.shutdown().await;
                        }
                        _ => {
                            let body = r#"{"ok":true}"#;
                            let resp = format!(
                                "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{}",
                                body.len(),
                                body
                            );
                            let _ = stream.write_all(resp.as_bytes()).await;
                            let _ = stream.shutdown().await;
                        }
                    }
                } else if req_str.starts_with("GET /always-truncated ") {
                    let body = "{\"files\":[";
                    let resp = format!(
                        "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{}",
                        body.len(),
                        body
                    );
                    let _ = stream.write_all(resp.as_bytes()).await;
                    let _ = stream.shutdown().await;
                } else {
                    let body = "<html>not json</html>";
                    let resp = format!(
                        "HTTP/1.1 200 OK\r\nContent-Type: text/html\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{}",
                        body.len(),
                        body
                    );
                    let _ = stream.write_all(resp.as_bytes()).await;
                    let _ = stream.shutdown().await;
                }
            });
        }
    });

    let hub = GoogleDriveHub::new("", 500.0).unwrap();
    hub.set_test_retry_backoff_ms(1);
    let mut acc = make_acc("strict-body-fault", true);
    acc.qps_limit = Some(500.0);
    hub.seed_test_access_token(&acc.id, "tok");

    let val = hub
        .inner
        .get_json_with_retry(&acc, &format!("http://{}/recover", addr), &[])
        .await
        .expect("StrictJsonOk should recover after mid-body disconnect and truncated JSON");
    assert_eq!(val["ok"], true);
    assert_eq!(hits.load(Ordering::SeqCst), 3);

    hits.store(0, Ordering::SeqCst);
    let eof_err = hub
        .inner
        .get_json_with_retry(&acc, &format!("http://{}/always-truncated", addr), &[])
        .await
        .expect_err("persistent truncated JSON should exhaust retries");
    assert_eq!(hits.load(Ordering::SeqCst), 7);
    assert_eq!(
        crate::gdrive::classify_error(&format!("{:#}", eof_err)),
        PoolErrorKind::Transient
    );

    hits.store(0, Ordering::SeqCst);
    let syntax_err = hub
        .inner
        .get_json_with_retry(&acc, &format!("http://{}/malformed", addr), &[])
        .await
        .expect_err("non-EOF malformed JSON should fail immediately");
    assert_eq!(hits.load(Ordering::SeqCst), 1);
    assert!(syntax_err.to_string().contains("无效 JSON 响应"));
}

#[tokio::test]
async fn test_strict_json_ok_rejects_oversized_body_and_respects_abort_ctx() {
    use crate::gdrive::http::{read_bounded_bytes, BoundedBodyError};
    use tokio::io::{AsyncReadExt, AsyncWriteExt};

    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    let oversize_hits = Arc::new(AtomicUsize::new(0));
    let oversize_hits_srv = oversize_hits.clone();
    let stall_entered = Arc::new(tokio::sync::Notify::new());
    let stall_entered_srv = stall_entered.clone();
    let stall_release = Arc::new(tokio::sync::Notify::new());
    let stall_release_srv = stall_release.clone();

    tokio::spawn(async move {
        while let Ok((mut stream, _)) = listener.accept().await {
            let oversize_hits = oversize_hits_srv.clone();
            let stall_entered = stall_entered_srv.clone();
            let stall_release = stall_release_srv.clone();
            tokio::spawn(async move {
                let mut req_buf = [0u8; 4096];
                let n = stream.read(&mut req_buf).await.unwrap_or(0);
                let req_str = String::from_utf8_lossy(&req_buf[..n]);

                if req_str.starts_with("GET /oversize ") {
                    oversize_hits.fetch_add(1, Ordering::SeqCst);
                    let resp = "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: 16777217\r\nConnection: close\r\n\r\n";
                    let _ = stream.write_all(resp.as_bytes()).await;
                    let _ = stream.shutdown().await;
                } else if req_str.starts_with("GET /chunked-oversize ") {
                    let resp = "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nTransfer-Encoding: chunked\r\nConnection: close\r\n\r\n14\r\n01234567890123456789\r\n0\r\n\r\n";
                    let _ = stream.write_all(resp.as_bytes()).await;
                    let _ = stream.shutdown().await;
                } else {
                    let resp = "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: 100\r\nConnection: close\r\n\r\n{\"partial\":";
                    let _ = stream.write_all(resp.as_bytes()).await;
                    let _ = stream.flush().await;
                    stall_entered.notify_one();
                    stall_release.notified().await;
                }
            });
        }
    });

    let hub = GoogleDriveHub::new("", 500.0).unwrap();
    hub.set_test_retry_backoff_ms(1);
    let mut acc = make_acc("strict-bounds", true);
    acc.qps_limit = Some(500.0);
    hub.seed_test_access_token(&acc.id, "tok");

    let err = hub
        .inner
        .get_json_with_retry(&acc, &format!("http://{}/oversize", addr), &[])
        .await
        .expect_err("oversized Content-Length must be rejected");
    assert_eq!(oversize_hits.load(Ordering::SeqCst), 1);
    assert!(err.to_string().contains("超过"));

    let chunked_resp = reqwest::Client::new()
        .get(format!("http://{}/chunked-oversize", addr))
        .send()
        .await
        .unwrap();
    assert!(matches!(
        read_bounded_bytes(chunked_resp, 10, None).await,
        Err(BoundedBodyError::TooLarge {
            max_bytes: 10,
            actual: None
        })
    ));

    let ctrl = Arc::new(crate::job_control::JobControl::new());
    let ctrl_trigger = ctrl.clone();
    let stall_entered_wait = stall_entered.clone();
    tokio::spawn(async move {
        stall_entered_wait.notified().await;
        ctrl_trigger.cancel();
    });
    let started = Instant::now();
    let outcome = hub
        .inner
        .get_json_with_retry_controlled(
            &acc,
            &format!("http://{}/stall-body", addr),
            &[],
            Some(RequestAbortCtx::from_control(Some(&ctrl))),
        )
        .await
        .unwrap();
    stall_release.notify_one();
    assert!(matches!(
        outcome,
        ControlledJsonOutcome::Aborted(AbortReason::UserCancelled)
    ));
    assert!(
        started.elapsed() < Duration::from_secs(2),
        "stalled body read should abort promptly on JobControl::cancel()"
    );
}

#[tokio::test]
async fn test_precancelled_abort_ctx_short_circuits_all_http_verbs_with_zero_hits() {
    let hits = Arc::new(AtomicUsize::new(0));
    let hits_srv = hits.clone();
    let base_url = spawn_mock_http_server(move |_| {
        hits_srv.fetch_add(1, Ordering::SeqCst);
        (200, r#"{"ok":true}"#.to_string(), 0)
    })
    .await;
    let url = format!("{}/drive/v3/files", base_url);

    let hub = GoogleDriveHub::new("", 100.0).unwrap();
    let mut acc = make_acc("precancel-acc", false);
    acc.qps_limit = Some(100.0);
    hub.seed_test_access_token(&acc.id, "cached_tok");

    let ctrl = crate::job_control::JobControl::new();
    ctrl.cancel();
    let user_ctx = RequestAbortCtx::from_control(Some(&ctrl));
    let body = json!({ "name": "test" });

    assert!(matches!(
        hub.inner
            .get_json_with_retry_controlled(&acc, &url, &[], Some(user_ctx))
            .await
            .unwrap(),
        ControlledJsonOutcome::Aborted(AbortReason::UserCancelled)
    ));
    assert!(matches!(
        hub.inner
            .post_json_with_retry_controlled(&acc, &url, &[], &body, Some(user_ctx))
            .await
            .unwrap(),
        ControlledJsonOutcome::Aborted(AbortReason::UserCancelled)
    ));
    assert!(matches!(
        hub.inner
            .patch_json_with_retry_controlled(&acc, &url, &[], &body, Some(user_ctx))
            .await
            .unwrap(),
        ControlledJsonOutcome::Aborted(AbortReason::UserCancelled)
    ));
    assert!(matches!(
        hub.inner
            .delete_generic_with_retry_controlled(&acc, &url, &[], Some(user_ctx))
            .await
            .unwrap(),
        ControlledJsonOutcome::Aborted(AbortReason::UserCancelled)
    ));

    let done_flag = AtomicBool::new(true);
    let peer_ctx = RequestAbortCtx::new(None, Some(&done_flag), None);
    assert!(matches!(
        hub.inner
            .get_json_with_retry_controlled(&acc, &url, &[], Some(peer_ctx))
            .await
            .unwrap(),
        ControlledJsonOutcome::Aborted(AbortReason::PeerAborted)
    ));

    assert_eq!(
        hits.load(Ordering::SeqCst),
        0,
        "pre-cancelled abort_ctx must short-circuit before sending any HTTP request"
    );
}

#[tokio::test]
async fn test_lenient_json_success_rejects_body_faults_without_retrying_writes() {
    use tokio::io::{AsyncReadExt, AsyncWriteExt};

    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    let post_hits = Arc::new(AtomicUsize::new(0));
    let post_hits_srv = post_hits.clone();
    let patch_hits = Arc::new(AtomicUsize::new(0));
    let patch_hits_srv = patch_hits.clone();

    tokio::spawn(async move {
        while let Ok((mut stream, _)) = listener.accept().await {
            let post_hits = post_hits_srv.clone();
            let patch_hits = patch_hits_srv.clone();
            tokio::spawn(async move {
                let mut req_buf = [0u8; 4096];
                let n = stream.read(&mut req_buf).await.unwrap_or(0);
                let req_str = String::from_utf8_lossy(&req_buf[..n]);

                if req_str.starts_with("POST /disconnect ") {
                    post_hits.fetch_add(1, Ordering::SeqCst);
                    let partial = "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: 64\r\nConnection: close\r\n\r\n{\"name\":\"op/1";
                    let _ = stream.write_all(partial.as_bytes()).await;
                    let _ = stream.shutdown().await;
                } else if req_str.starts_with("PATCH /truncated ") {
                    patch_hits.fetch_add(1, Ordering::SeqCst);
                    let body = "{\"id\":\"file-1";
                    let resp = format!(
                        "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{}",
                        body.len(),
                        body
                    );
                    let _ = stream.write_all(resp.as_bytes()).await;
                    let _ = stream.shutdown().await;
                }
            });
        }
    });

    let hub = GoogleDriveHub::new("", 500.0).unwrap();
    hub.set_test_retry_backoff_ms(1);
    let mut acc = make_acc("lenient-write-fault", false);
    acc.qps_limit = Some(500.0);
    hub.seed_test_access_token(&acc.id, "tok");

    let post_err = hub
        .inner
        .post_json_with_retry(
            &acc,
            &format!("http://{}/disconnect", addr),
            &[],
            &json!({"projectId": "p1"}),
        )
        .await
        .expect_err("mid-body disconnect on POST 200 must return an error instead of {}");
    assert_eq!(
        post_hits.load(Ordering::SeqCst),
        1,
        "non-idempotent POST must not be retried after response headers arrive"
    );
    assert!(post_err.to_string().contains("读取响应体"));

    let patch_err = hub
        .inner
        .patch_json_with_retry(
            &acc,
            &format!("http://{}/truncated", addr),
            &[],
            &json!({"name": "renamed"}),
        )
        .await
        .expect_err("truncated JSON on PATCH 200 must return an error instead of {}");
    assert_eq!(
        patch_hits.load(Ordering::SeqCst),
        1,
        "non-idempotent PATCH must not be retried after response headers arrive"
    );
    assert!(patch_err.to_string().contains("无效 JSON 响应"));
}

#[tokio::test]
async fn test_empty_or_not_found_success_drains_bounded_body_for_keep_alive() {
    use tokio::io::{AsyncReadExt, AsyncWriteExt};

    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    let accepted_conns = Arc::new(AtomicUsize::new(0));
    let accepted_conns_srv = accepted_conns.clone();
    let handled_reqs = Arc::new(AtomicUsize::new(0));
    let handled_reqs_srv = handled_reqs.clone();

    tokio::spawn(async move {
        while let Ok((mut stream, _)) = listener.accept().await {
            accepted_conns_srv.fetch_add(1, Ordering::SeqCst);
            let handled_reqs = handled_reqs_srv.clone();
            tokio::spawn(async move {
                let mut buf = vec![0u8; 4096];
                loop {
                    let n = match stream.read(&mut buf).await {
                        Ok(0) | Err(_) => break,
                        Ok(n) => n,
                    };
                    let req_str = String::from_utf8_lossy(&buf[..n]);
                    handled_reqs.fetch_add(1, Ordering::SeqCst);
                    let (status, body) = if req_str.contains("/item-404") {
                        ("404 Not Found", r#"{"error":{"message":"file not found"}}"#)
                    } else {
                        ("200 OK", r#"{"deleted":true}"#)
                    };
                    let resp = format!(
                        "HTTP/1.1 {}\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: keep-alive\r\n\r\n{}",
                        status,
                        body.len(),
                        body
                    );
                    if stream.write_all(resp.as_bytes()).await.is_err() {
                        break;
                    }
                }
            });
        }
    });

    let hub = GoogleDriveHub::new("", 500.0).unwrap();
    let mut acc = make_acc("drain-keepalive", false);
    acc.qps_limit = Some(500.0);
    hub.seed_test_access_token(&acc.id, "tok");

    hub.inner
        .delete_generic_with_retry(&acc, &format!("http://{}/item-404", addr), &[])
        .await
        .expect("404 DELETE should drain body and succeed");
    hub.inner
        .delete_generic_with_retry(&acc, &format!("http://{}/item-200", addr), &[])
        .await
        .expect("200 DELETE should drain body and succeed");

    assert_eq!(handled_reqs.load(Ordering::SeqCst), 2);
    assert_eq!(
        accepted_conns.load(Ordering::SeqCst),
        1,
        "draining bounded DELETE bodies should keep HTTP/1.1 connection reusable"
    );
}

#[tokio::test]
async fn test_http_retry_401_propagates_oauth_refresh_failure_without_stale_retry() {
    use axum::http::StatusCode as AxumStatus;
    use axum::routing::{get, post};

    let token_hits = Arc::new(AtomicUsize::new(0));
    let token_hits_srv = token_hits.clone();
    let api_hits = Arc::new(AtomicUsize::new(0));
    let api_hits_srv = api_hits.clone();

    let router = axum::Router::new()
        .route(
            "/token",
            post(move || {
                let c = token_hits_srv.clone();
                async move {
                    c.fetch_add(1, Ordering::SeqCst);
                    (
                        AxumStatus::BAD_REQUEST,
                        r#"{"error":"invalid_grant","error_description":"Token has been revoked"}"#,
                    )
                }
            }),
        )
        .route(
            "/api/resource",
            get(move || {
                let c = api_hits_srv.clone();
                async move {
                    c.fetch_add(1, Ordering::SeqCst);
                    (AxumStatus::UNAUTHORIZED, r#"{"error":"expired"}"#)
                }
            }),
        );

    let base_url = spawn_axum_mock_server(router).await;
    let hub = GoogleDriveHub::new("", 100.0).unwrap();
    hub.set_test_token_uri_override(format!("{}/token", base_url));
    let acc = make_sa_account_with_token_uri("sa-401-refresh-fail", false, String::new());
    hub.seed_test_access_token(&acc.id, "stale_tok");

    let err = hub
        .inner
        .get_json_with_retry(&acc, &format!("{}/api/resource", base_url), &[])
        .await
        .expect_err("failing OAuth refresh on 401 must propagate immediately");
    let msg = format!("{:#}", err);
    assert!(
        msg.contains("刷新 OAuth 令牌失败")
            && !msg.to_ascii_lowercase().contains("http 401")
            && msg.contains("HTTP 400"),
        "expected refresh error cause without HTTP 401 poisoning, got: {}",
        msg
    );
    assert_eq!(crate::gdrive::classify_error(&msg), PoolErrorKind::AuthDead);
    assert_eq!(token_hits.load(Ordering::SeqCst), 1);
    assert_eq!(
        api_hits.load(Ordering::SeqCst),
        1,
        "must not retry API call with stale token after OAuth refresh fails"
    );
}

#[tokio::test]
async fn test_http_retry_401_token_refresh_error_classification_preserves_transient_and_rate_limit()
{
    use axum::http::StatusCode as AxumStatus;
    use axum::routing::{get, post};

    let router = axum::Router::new()
        .route(
            "/token-503",
            post(|| async { (AxumStatus::SERVICE_UNAVAILABLE, "oauth backend unavailable") }),
        )
        .route(
            "/token-429",
            post(|| async { (AxumStatus::TOO_MANY_REQUESTS, "rate limit exceeded") }),
        )
        .route(
            "/token-400",
            post(|| async {
                (
                    AxumStatus::BAD_REQUEST,
                    r#"{"error":"invalid_grant","error_description":"Token has been revoked"}"#,
                )
            }),
        )
        .route(
            "/api/resource",
            get(|| async { (AxumStatus::UNAUTHORIZED, r#"{"error":"expired"}"#) }),
        );

    let base_url = spawn_axum_mock_server(router).await;

    for (token_path, expected_kind) in [
        ("/token-503", PoolErrorKind::Transient),
        ("/token-429", PoolErrorKind::RateLimited),
        ("/token-400", PoolErrorKind::AuthDead),
    ] {
        let hub = GoogleDriveHub::new("", 100.0).unwrap();
        hub.set_test_token_uri_override(format!("{}{}", base_url, token_path));
        let acc = make_sa_account_with_token_uri(
            &format!("sa-401-cls-{}", token_path.trim_start_matches('/')),
            false,
            String::new(),
        );
        hub.seed_test_access_token(&acc.id, "stale_tok");

        let err = hub
            .inner
            .get_json_with_retry(&acc, &format!("{}/api/resource", base_url), &[])
            .await
            .expect_err("failed token refresh after 401 must return error");
        let msg = format!("{:#}", err);
        assert!(
            !msg.to_ascii_lowercase().contains("http 401"),
            "refresh error chain for {} must not embed 'http 401': {}",
            token_path,
            msg
        );
        assert_eq!(
            crate::gdrive::classify_error(&msg),
            expected_kind,
            "unexpected classification for {}: {}",
            token_path,
            msg
        );
    }
}
