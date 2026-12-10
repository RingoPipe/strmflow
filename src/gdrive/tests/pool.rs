use super::helpers::*;
use crate::gdrive::*;
use crate::models::PoolScheduleStrategy;
use anyhow::anyhow;

#[test]
fn test_pool_scheduler_strategies_cooldown_and_drive_denial() {
    let hub = GoogleDriveHub::new("", 4.0).unwrap();
    let accts = vec![
        make_acc("a1", true),
        make_acc("a2", true),
        make_acc("a3", false),
    ];
    let empty = HashSet::new();

    // Failover always picks first healthy account
    let picked = hub
        .select_from_pool(
            "p1",
            PoolScheduleStrategy::Failover,
            &accts,
            "d1",
            &empty,
            false,
        )
        .unwrap();
    assert_eq!(picked.id, "a1");

    // Require write skips read-only a1 & a2 and picks a3
    let w = hub
        .select_from_pool(
            "p1",
            PoolScheduleStrategy::Failover,
            &accts,
            "d1",
            &empty,
            true,
        )
        .unwrap();
    assert_eq!(w.id, "a3");

    // Cooling down a1 shifts failover to a2
    hub.record_pool_error("a1", "d1", PoolErrorKind::RateLimited, 15, "HTTP 429");
    let picked2 = hub
        .select_from_pool(
            "p1",
            PoolScheduleStrategy::Failover,
            &accts,
            "d1",
            &empty,
            false,
        )
        .unwrap();
    assert_eq!(picked2.id, "a2");

    // Drive denial isolates a2 only for drive d1 (still healthy for d2!)
    hub.record_pool_error("a2", "d1", PoolErrorKind::DriveDenied, 15, "HTTP 404");
    let picked_d1 = hub
        .select_from_pool(
            "p1",
            PoolScheduleStrategy::Failover,
            &accts,
            "d1",
            &empty,
            false,
        )
        .unwrap();
    assert_eq!(picked_d1.id, "a3");
    let picked_d2 = hub
        .select_from_pool(
            "p1",
            PoolScheduleStrategy::Failover,
            &accts,
            "d2",
            &empty,
            false,
        )
        .unwrap();
    assert_eq!(picked_d2.id, "a2");

    // LeastInflight picks the idle account when another is busy
    hub.reset_accounts_health(&["a1".into(), "a2".into(), "a3".into()]);
    let _busy1 = hub.begin_account_call("a1");
    let _busy2 = hub.begin_account_call("a2");
    let idle = hub
        .select_from_pool(
            "p2",
            PoolScheduleStrategy::LeastInflight,
            &accts,
            "d1",
            &empty,
            false,
        )
        .unwrap();
    assert_eq!(idle.id, "a3");
}

#[tokio::test]
async fn test_pooled_wrappers_empty_pool_and_writable_guards() {
    let hub = GoogleDriveHub::new("", 20.0).unwrap();
    let ro = make_acc("ro-only", true);

    let dl_err = hub
        .download_file_bytes_pooled(&[], "p1", PoolScheduleStrategy::RoundRobin, 60, "d1", "f1")
        .await
        .expect_err("empty pool should fail");
    assert!(dl_err.to_string().contains("号池内无可用账号"));

    let trash_err = hub
        .trash_file_pooled(
            std::slice::from_ref(&ro),
            "p1",
            PoolScheduleStrategy::RoundRobin,
            60,
            "d1",
            "f1",
        )
        .await
        .expect_err("read-only account must be skipped for trash_file_pooled");
    assert!(trash_err.to_string().contains("无可用可写账号执行回收操作"));

    let ro_ctx = PoolCallCtx {
        candidates: std::slice::from_ref(&ro),
        pool_key: "p1",
        strategy: PoolScheduleStrategy::RoundRobin,
        cooldown_base_secs: 60,
    };
    let rename_err = hub
        .rename_file_pooled(ro_ctx, "d1", "f1", "n")
        .await
        .expect_err("read-only account must be skipped for rename_file_pooled");
    assert!(rename_err
        .to_string()
        .contains("无可用可写账号执行改名操作"));

    let move_err = hub
        .move_file_parent_pooled(ro_ctx, "d1", "f1", "p0", "p1")
        .await
        .expect_err("read-only account must be skipped for move_file_parent_pooled");
    assert!(move_err.to_string().contains("无可用可写账号执行移动操作"));

    let upload_err = hub
        .upload_metadata_file_pooled(
            std::slice::from_ref(&ro),
            "p1",
            PoolScheduleStrategy::RoundRobin,
            60,
            "d1",
            "p0",
            None,
            "a.nfo",
            b"hi",
        )
        .await
        .expect_err("read-only account must be skipped for upload_metadata_file_pooled");
    assert!(upload_err
        .to_string()
        .contains("无可用可写账号执行元数据上传"));
}

#[tokio::test]
async fn test_execute_pooled_failover_cooldown_fatal_and_download_quota_confirmation() {
    use crate::gdrive::pool::PooledCallOptions;

    let hub = GoogleDriveHub::new("", 20.0).unwrap();
    let a1 = make_acc("p-a1", false);
    let a2 = make_acc("p-a2", false);
    let a3 = make_acc("p-a3", false);
    let candidates = vec![a1.clone(), a2.clone(), a3.clone()];

    // 1. RateLimited on a1 puts a1 on cooldown and fails over to a2
    let tried_ids = Arc::new(Mutex::new(Vec::<String>::new()));
    let tried_clone = tried_ids.clone();
    let res = hub
        .execute_pooled(
            &candidates,
            PooledCallOptions {
                pool_key: "test-rl",
                strategy: PoolScheduleStrategy::Failover,
                cooldown_base_secs: 30,
                drive_id: "drv1",
                max_attempt_cap: 5,
                require_writable: false,
                record_drive_denied: true,
                empty_pool_msg: "empty",
                download_quota_file_id: None,
            },
            move |acc| {
                let tried = tried_clone.clone();
                async move {
                    tried.lock().push(acc.id.clone());
                    if acc.id == "p-a1" {
                        Err(anyhow!(
                            "Google Drive API hard error HTTP 429: rateLimitExceeded"
                        ))
                    } else {
                        Ok(acc.id)
                    }
                }
            },
        )
        .await
        .unwrap();
    assert_eq!(res, "p-a2");
    assert_eq!(
        *tried_ids.lock(),
        vec!["p-a1".to_string(), "p-a2".to_string()]
    );
    let snaps = hub.get_account_health_snapshots(&candidates);
    let snap_a1 = snaps.iter().find(|s| s.account_id == "p-a1").unwrap();
    assert_eq!(
        snap_a1.status, "cooling",
        "a1 must be cooling down after RateLimited"
    );
    assert!(snap_a1.cooldown_remaining_secs > 0);

    // 2. Fatal fast-fails on first account without trying second account
    hub.reset_accounts_health(&["p-a1".into(), "p-a2".into(), "p-a3".into()]);
    let fatal_tried = Arc::new(Mutex::new(Vec::<String>::new()));
    let fatal_clone = fatal_tried.clone();
    let fatal_err = hub
        .execute_pooled::<String, _, _>(
            &candidates,
            PooledCallOptions {
                pool_key: "test-fatal",
                strategy: PoolScheduleStrategy::Failover,
                cooldown_base_secs: 30,
                drive_id: "drv1",
                max_attempt_cap: 5,
                require_writable: false,
                record_drive_denied: true,
                empty_pool_msg: "empty",
                download_quota_file_id: None,
            },
            move |acc| {
                let tried = fatal_clone.clone();
                async move {
                    tried.lock().push(acc.id.clone());
                    Err(anyhow!("unexpected fatal parse error"))
                }
            },
        )
        .await
        .expect_err("Fatal error should fast-fail");
    assert!(fatal_err
        .to_string()
        .contains("unexpected fatal parse error"));
    assert_eq!(
        fatal_tried.lock().len(),
        1,
        "Fatal must not fail over to other accounts"
    );

    // 3. DownloadQuota stops after 2 accounts confirm (does NOT try 3rd account)
    hub.reset_accounts_health(&["p-a1".into(), "p-a2".into(), "p-a3".into()]);
    let dq_tried = Arc::new(Mutex::new(Vec::<String>::new()));
    let dq_clone = dq_tried.clone();
    let dq_err = hub
        .execute_pooled::<Vec<u8>, _, _>(
            &candidates,
            PooledCallOptions {
                pool_key: "test-dq",
                strategy: PoolScheduleStrategy::Failover,
                cooldown_base_secs: 30,
                drive_id: "drv1",
                max_attempt_cap: 5,
                require_writable: false,
                record_drive_denied: true,
                empty_pool_msg: "empty",
                download_quota_file_id: Some("file-999"),
            },
            move |acc| {
                let tried = dq_clone.clone();
                async move {
                    tried.lock().push(acc.id.clone());
                    Err(anyhow!("HTTP 403 downloadQuotaExceeded"))
                }
            },
        )
        .await
        .expect_err("DownloadQuota confirmed by 2 accounts must bail");
    assert!(dq_err.to_string().contains("file-999"));
    assert!(dq_err.to_string().contains("已由 2 个账号确认"));
    assert_eq!(
        dq_tried.lock().len(),
        2,
        "DownloadQuota threshold must stop after 2 accounts without trying 3rd"
    );
}

#[tokio::test]
async fn test_classify_error_401_and_midstream_transient_errors() {
    assert_eq!(
        GoogleDriveHub::classify_error("Download file f1 failed (401 Unauthorized): invalid"),
        PoolErrorKind::AuthDead
    );
    assert_eq!(
        GoogleDriveHub::classify_error(
            "Resumable upload initiation failed (401 Unauthorized): expired"
        ),
        PoolErrorKind::AuthDead
    );
    assert_eq!(
        GoogleDriveHub::classify_error("Google Drive API hard error HTTP 401: revoked"),
        PoolErrorKind::AuthDead
    );
    assert_eq!(
        GoogleDriveHub::classify_error(
            "Streaming download interrupted for file f1: error reading a body from connection"
        ),
        PoolErrorKind::Transient
    );
    assert_eq!(
        GoogleDriveHub::classify_error(
            "Streaming download incomplete for file f1: received 1024 of 65536 bytes (unexpected eof)"
        ),
        PoolErrorKind::Transient
    );
    assert_eq!(
        GoogleDriveHub::classify_error(
            "Download file f1 network error: error sending request for url (https://www.googleapis.com/drive/v3/files/f1)"
        ),
        PoolErrorKind::Transient
    );
    assert_eq!(
        GoogleDriveHub::classify_error(
            "error sending request for url (https://www.googleapis.com/upload/drive/v3/files)"
        ),
        PoolErrorKind::Transient
    );
}
