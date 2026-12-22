use super::helpers::*;
use crate::gdrive::*;
use crate::models::{GoogleAccount, PoolScheduleStrategy};
use anyhow::anyhow;
use std::sync::atomic::AtomicUsize;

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
        .pool()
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
        .pool()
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
    hub.pool()
        .record_pool_error("a1", "d1", PoolErrorKind::RateLimited, 15, "HTTP 429");
    let picked2 = hub
        .pool()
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
    hub.pool()
        .record_pool_error("a2", "d1", PoolErrorKind::DriveDenied, 15, "HTTP 404");
    let picked_d1 = hub
        .pool()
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
        .pool()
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
    let _busy1 = hub.pool().begin_account_call("a1");
    let _busy2 = hub.pool().begin_account_call("a2");
    let idle = hub
        .pool()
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
        .pool()
        .download_file_bytes_pooled(&[], "p1", PoolScheduleStrategy::RoundRobin, 60, "d1", "f1")
        .await
        .expect_err("empty pool should fail");
    assert!(dl_err.to_string().contains("号池内无可用账号"));

    let trash_err = hub
        .pool()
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
        .pool()
        .rename_file_pooled(ro_ctx, "d1", "f1", "n")
        .await
        .expect_err("read-only account must be skipped for rename_file_pooled");
    assert!(rename_err
        .to_string()
        .contains("无可用可写账号执行改名操作"));

    let move_err = hub
        .pool()
        .move_file_parent_pooled(ro_ctx, "d1", "f1", "p0", "p1")
        .await
        .expect_err("read-only account must be skipped for move_file_parent_pooled");
    assert!(move_err.to_string().contains("无可用可写账号执行移动操作"));

    let upload_err = hub
        .pool()
        .upload_metadata_file_pooled(
            ro_ctx,
            UploadFileRequest {
                drive_id: "d1",
                parent_id: "p0",
                existing_file_id: None,
                file_name: "a.nfo",
            },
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
        .pool()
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
                control: None,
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
    let snaps = hub.pool().get_account_health_snapshots(&candidates);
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
        .pool()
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
                control: None,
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
        .pool()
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
                control: None,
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
        crate::gdrive::classify_error("下载文件 f1 失败 (401 Unauthorized)：invalid"),
        PoolErrorKind::AuthDead
    );
    assert_eq!(
        crate::gdrive::classify_error("初始化断点续传失败 (401 Unauthorized)：expired"),
        PoolErrorKind::AuthDead
    );
    assert_eq!(
        crate::gdrive::classify_error("Google Drive API 返回错误 (HTTP 401)：revoked"),
        PoolErrorKind::AuthDead
    );
    assert_eq!(
        crate::gdrive::classify_error("流式下载文件 f1 中断：连接已关闭"),
        PoolErrorKind::Transient
    );
    assert_eq!(
        crate::gdrive::classify_error(
            "流式下载文件 f1 不完整：已接收 1024/65536 字节（意外到达末尾）"
        ),
        PoolErrorKind::Transient
    );
    assert_eq!(
        crate::gdrive::classify_error("下载文件 f1 发生网络错误"),
        PoolErrorKind::Transient
    );
    assert_eq!(
        crate::gdrive::classify_error("初始化断点续传发生网络错误"),
        PoolErrorKind::Transient
    );
    assert_eq!(
        crate::gdrive::classify_error(
            "断点续传分片 (bytes 0-15/16) 完成响应 JSON 被截断（意外到达末尾）"
        ),
        PoolErrorKind::Transient
    );
    assert_eq!(
        crate::gdrive::classify_error(
            "Google API 超过最大重试次数 (HTTP 429)（https://www.googleapis.com/drive/v3/files）"
        ),
        PoolErrorKind::RateLimited
    );
    assert_eq!(
        crate::gdrive::classify_error("下载文件 f1 失败 (503 Service Unavailable)：unavailable"),
        PoolErrorKind::Transient
    );
    assert_eq!(
        crate::gdrive::classify_error(
            "文件下载体积超过内存安全上限 (64 MiB)，已中断以防止内存溢出"
        ),
        PoolErrorKind::Fatal
    );
    assert_eq!(
        crate::gdrive::classify_error(
            "error sending request for url (https://www.googleapis.com/upload/drive/v3/files)"
        ),
        PoolErrorKind::Transient
    );
}

#[test]
fn test_classify_error_for_op_read_vs_write_and_precedence() {
    for msg in [
        "Google Drive API 返回错误 (HTTP 403)：Forbidden",
        "上传元数据文件失败 (HTTP 403)：Forbidden",
        "初始化断点续传失败 (403 Forbidden)：insufficientFilePermissions",
        "insufficientFilePermissions",
    ] {
        assert_eq!(
            crate::gdrive::classify_error_for_op(msg, true),
            PoolErrorKind::WriteDenied,
            "expected WriteDenied on write for: {}",
            msg
        );
        assert_eq!(
            crate::gdrive::classify_error_for_op(msg, false),
            PoolErrorKind::DriveDenied,
            "expected DriveDenied on read for: {}",
            msg
        );
    }

    for msg in [
        "Google Drive API 返回错误 (HTTP 404)：File not found",
        "断点续传会话已过期或不存在 (404 Not Found)：gone",
        "teamDriveFileNotFound",
    ] {
        assert_eq!(
            crate::gdrive::classify_error_for_op(msg, true),
            PoolErrorKind::Fatal,
            "write 404 must not classify as drive/write denial: {}",
            msg
        );
        assert_eq!(
            crate::gdrive::classify_error_for_op(msg, false),
            PoolErrorKind::NotFound,
            "item-scoped read 404 must classify as NotFound: {}",
            msg
        );
        assert_eq!(
            crate::gdrive::classify_drive_scoped_error(msg),
            PoolErrorKind::DriveDenied,
            "drive-scoped 404 must classify as DriveDenied: {}",
            msg
        );
    }

    // Auth and quota errors still take precedence over HTTP 403 on writes.
    assert_eq!(
        crate::gdrive::classify_error_for_op(
            "Google Drive API 返回错误 (HTTP 403)：userRateLimitExceeded",
            true
        ),
        PoolErrorKind::RateLimited
    );
    assert_eq!(
        crate::gdrive::classify_error_for_op(
            "Google Drive API 返回错误 (HTTP 403)：dailyLimitExceeded",
            true
        ),
        PoolErrorKind::DailyQuota
    );
    assert_eq!(
        crate::gdrive::classify_error_for_op("HTTP 401 Unauthorized", true),
        PoolErrorKind::AuthDead
    );
}

#[tokio::test]
async fn test_write_denied_isolation_ttl_expiry_and_reset() {
    let hub = GoogleDriveHub::new("", 20.0).unwrap();
    let a1 = make_acc("w-a1", false);
    let a2 = make_acc("w-a2", false);
    let accts = vec![a1.clone(), a2.clone()];
    let empty = HashSet::new();

    // WriteDenied blocks writes on d1 only; reads on d1 and writes on d2 stay eligible.
    hub.pool().record_pool_error(
        "w-a1",
        "d1",
        PoolErrorKind::WriteDenied,
        15,
        "HTTP 403 insufficientFilePermissions",
    );

    let snaps = hub.pool().get_account_health_snapshots(&accts);
    let snap_a1 = snaps.iter().find(|s| s.account_id == "w-a1").unwrap();
    assert!(
        snap_a1.denied_drives.is_empty(),
        "WriteDenied must not populate AccountHealthSnapshot::denied_drives"
    );
    assert_eq!(snap_a1.write_denied_drives, vec!["d1".to_string()]);
    assert_eq!(snap_a1.status, "healthy");

    assert_eq!(
        hub.pool()
            .select_from_pool(
                "p-split",
                PoolScheduleStrategy::Failover,
                &accts,
                "d1",
                &empty,
                false
            )
            .unwrap()
            .id,
        "w-a1"
    );
    assert_eq!(
        hub.pool()
            .select_from_pool(
                "p-split",
                PoolScheduleStrategy::Failover,
                &accts,
                "d1",
                &empty,
                true
            )
            .unwrap()
            .id,
        "w-a2"
    );
    assert_eq!(
        hub.pool()
            .select_from_pool(
                "p-split",
                PoolScheduleStrategy::Failover,
                &accts,
                "d2",
                &empty,
                true
            )
            .unwrap()
            .id,
        "w-a1"
    );

    // invalidate_account_cache clears both read and write denials.
    hub.pool()
        .record_pool_error("w-a1", "d2", PoolErrorKind::DriveDenied, 15, "HTTP 403");
    hub.invalidate_account_cache("w-a1");
    assert_eq!(
        hub.pool()
            .select_from_pool(
                "p-split",
                PoolScheduleStrategy::Failover,
                &accts,
                "d1",
                &empty,
                true
            )
            .unwrap()
            .id,
        "w-a1"
    );
    assert_eq!(
        hub.pool()
            .select_from_pool(
                "p-split",
                PoolScheduleStrategy::Failover,
                &accts,
                "d2",
                &empty,
                false
            )
            .unwrap()
            .id,
        "w-a1"
    );

    // Expired read and write denials recover automatically without reset_accounts_health.
    hub.pool().set_drive_denial_ttl(Duration::from_secs(60));
    hub.pool()
        .record_pool_error("w-a1", "d1", PoolErrorKind::DriveDenied, 15, "HTTP 403");
    hub.pool()
        .record_pool_error("w-a2", "d1", PoolErrorKind::WriteDenied, 15, "HTTP 403");

    assert_eq!(
        hub.pool()
            .select_from_pool(
                "p-ttl",
                PoolScheduleStrategy::Failover,
                &accts,
                "d1",
                &empty,
                false
            )
            .unwrap()
            .id,
        "w-a2"
    );
    assert!(hub
        .pool()
        .select_from_pool(
            "p-ttl",
            PoolScheduleStrategy::Failover,
            &accts,
            "d1",
            &empty,
            true
        )
        .is_none());

    hub.advance_clock(Duration::from_secs(61));

    let snaps_after = hub.pool().get_account_health_snapshots(&accts);
    assert!(snaps_after
        .iter()
        .find(|s| s.account_id == "w-a1")
        .unwrap()
        .denied_drives
        .is_empty());
    assert_eq!(
        hub.pool()
            .select_from_pool(
                "p-ttl",
                PoolScheduleStrategy::Failover,
                &accts,
                "d1",
                &empty,
                false
            )
            .unwrap()
            .id,
        "w-a1"
    );
    assert_eq!(
        hub.pool()
            .select_from_pool(
                "p-ttl",
                PoolScheduleStrategy::Failover,
                &accts,
                "d1",
                &empty,
                true
            )
            .unwrap()
            .id,
        "w-a1"
    );
}

#[tokio::test]
async fn test_pooled_write_wrappers_http_403_and_404_do_not_poison_reads() {
    use axum::extract::{Path as AxumPath, Query, State};
    use axum::http::{HeaderMap, StatusCode};
    use axum::response::IntoResponse;
    use axum::routing::{get, post};
    use axum::Router;
    use std::collections::HashMap as StdHashMap;

    #[derive(Default)]
    struct WriteMockState {
        mode: Mutex<StatusCode>,
        base_url: Mutex<String>,
    }

    fn bearer_tok(headers: &HeaderMap) -> String {
        headers
            .get(axum::http::header::AUTHORIZATION)
            .and_then(|v| v.to_str().ok())
            .and_then(|s| s.strip_prefix("Bearer "))
            .unwrap_or("")
            .to_string()
    }

    async fn mock_download(
        AxumPath(_id): AxumPath<String>,
        headers: HeaderMap,
    ) -> impl IntoResponse {
        let tok = bearer_tok(&headers);
        (StatusCode::OK, format!("bytes-from-{}", tok).into_bytes())
    }

    async fn mock_patch_file(
        State(st): State<Arc<WriteMockState>>,
        AxumPath(id): AxumPath<String>,
        headers: HeaderMap,
    ) -> impl IntoResponse {
        let tok = bearer_tok(&headers);
        if tok == "tok_viewer" {
            let code = *st.mode.lock();
            let msg = if code == StatusCode::FORBIDDEN {
                r#"{"error":{"code":403,"message":"insufficientFilePermissions"}}"#
            } else {
                r#"{"error":{"code":404,"message":"File not found"}}"#
            };
            return (code, msg.to_string());
        }
        (StatusCode::OK, format!(r#"{{"id":"{}","name":"ok"}}"#, id))
    }

    async fn mock_create_folder(
        State(st): State<Arc<WriteMockState>>,
        headers: HeaderMap,
    ) -> impl IntoResponse {
        let tok = bearer_tok(&headers);
        if tok == "tok_viewer" {
            let code = *st.mode.lock();
            let msg = if code == StatusCode::FORBIDDEN {
                r#"{"error":{"code":403,"message":"Forbidden"}}"#
            } else {
                r#"{"error":{"code":404,"message":"File not found"}}"#
            };
            return (code, msg.to_string());
        }
        (
            StatusCode::OK,
            r#"{"id":"folder_new","name":"Sub","mimeType":"application/vnd.google-apps.folder","parents":["p0"]}"#.to_string(),
        )
    }

    async fn mock_upload(
        State(st): State<Arc<WriteMockState>>,
        Query(q): Query<StdHashMap<String, String>>,
        headers: HeaderMap,
    ) -> impl IntoResponse {
        let tok = bearer_tok(&headers);
        if tok == "tok_viewer" {
            let code = *st.mode.lock();
            let msg = if code == StatusCode::FORBIDDEN {
                r#"{"error":{"code":403,"message":"insufficientFilePermissions"}}"#
            } else {
                r#"{"error":{"code":404,"message":"File not found"}}"#
            };
            return (code, HeaderMap::new(), msg.to_string());
        }
        if q.get("uploadType").map(String::as_str) == Some("resumable") {
            let mut resp_headers = HeaderMap::new();
            let loc = format!("{}/resumable/session_ok", *st.base_url.lock());
            resp_headers.insert(axum::http::header::LOCATION, loc.parse().unwrap());
            return (StatusCode::OK, resp_headers, String::new());
        }
        (
            StatusCode::OK,
            HeaderMap::new(),
            r#"{"id":"meta_new","name":"a.nfo","mimeType":"text/plain","parents":["p0"],"size":"2"}"#
                .to_string(),
        )
    }

    async fn mock_resumable_put() -> impl IntoResponse {
        (
            StatusCode::OK,
            r#"{"id":"up_new","name":"up.bin","mimeType":"application/octet-stream","parents":["p0"],"size":"5"}"#,
        )
    }

    let state = Arc::new(WriteMockState {
        mode: Mutex::new(StatusCode::FORBIDDEN),
        base_url: Mutex::new(String::new()),
    });
    let router = Router::new()
        .route(
            "/drive/v3/files/:id",
            get(mock_download).patch(mock_patch_file),
        )
        .route("/drive/v3/files", post(mock_create_folder))
        .route("/upload/drive/v3/files", post(mock_upload))
        .route(
            "/resumable/session_ok",
            axum::routing::put(mock_resumable_put),
        )
        .with_state(state.clone());

    let base_url = spawn_axum_mock_server(router).await;
    *state.base_url.lock() = base_url.clone();

    let tmp_dir = tempfile::tempdir().unwrap();
    let upload_src = tmp_dir.path().join("payload.bin");
    std::fs::write(&upload_src, b"hello").unwrap();

    let viewer = make_acc("viewer", false);
    let writer = make_acc("writer", false);
    let pool = vec![viewer.clone(), writer.clone()];
    let empty = HashSet::new();

    for op_name in [
        "trash",
        "rename",
        "move",
        "upload_metadata",
        "upload_resumable",
        "create_folder",
    ] {
        *state.mode.lock() = StatusCode::FORBIDDEN;
        let hub = GoogleDriveHub::new_with_base_urls("", 200.0, &base_url, &base_url).unwrap();
        hub.auth().seed_access_token(&viewer.id, "tok_viewer");
        hub.auth().seed_access_token(&writer.id, "tok_writer");

        let ctx = PoolCallCtx {
            candidates: &pool,
            pool_key: "p-write-403",
            strategy: PoolScheduleStrategy::Failover,
            cooldown_base_secs: 10,
        };
        match op_name {
            "trash" => {
                hub.pool()
                    .trash_file_pooled(
                        &pool,
                        "p-write-403",
                        PoolScheduleStrategy::Failover,
                        10,
                        "d1",
                        "f1",
                    )
                    .await
                    .expect("trash should fail over to writer");
            }
            "rename" => {
                hub.pool()
                    .rename_file_pooled(ctx, "d1", "f1", "new.mkv")
                    .await
                    .expect("rename should fail over to writer");
            }
            "move" => {
                hub.pool()
                    .move_file_parent_pooled(ctx, "d1", "f1", "p0", "p1")
                    .await
                    .expect("move should fail over to writer");
            }
            "upload_metadata" => {
                hub.pool()
                    .upload_metadata_file_pooled(
                        ctx,
                        UploadFileRequest {
                            drive_id: "d1",
                            parent_id: "p0",
                            existing_file_id: None,
                            file_name: "a.nfo",
                        },
                        b"hi",
                    )
                    .await
                    .expect("metadata upload should fail over to writer");
            }
            "upload_resumable" => {
                hub.pool()
                    .upload_file_resumable_pooled(
                        ctx,
                        UploadFileRequest {
                            drive_id: "d1",
                            parent_id: "p0",
                            existing_file_id: None,
                            file_name: "up.bin",
                        },
                        &upload_src,
                    )
                    .await
                    .expect("resumable upload should fail over to writer");
            }
            "create_folder" => {
                hub.pool()
                    .create_folder_pooled(ctx, "d1", "p0", "Sub")
                    .await
                    .expect("create_folder should fail over to writer");
            }
            _ => unreachable!(),
        }

        let snaps = hub.pool().get_account_health_snapshots(&pool);
        let viewer_snap = snaps.iter().find(|s| s.account_id == "viewer").unwrap();
        assert!(
            viewer_snap.denied_drives.is_empty(),
            "op {} HTTP 403 must leave denied_drives empty, got {:?}",
            op_name,
            viewer_snap.denied_drives
        );
        assert_eq!(
            hub.pool()
                .select_from_pool(
                    "p-read-check",
                    PoolScheduleStrategy::Failover,
                    &pool,
                    "d1",
                    &empty,
                    false
                )
                .unwrap()
                .id,
            "viewer",
            "op {} HTTP 403 must keep viewer eligible for reads",
            op_name
        );
        assert_eq!(
            hub.pool()
                .select_from_pool(
                    "p-write-check",
                    PoolScheduleStrategy::Failover,
                    &pool,
                    "d1",
                    &empty,
                    true
                )
                .unwrap()
                .id,
            "writer",
            "op {} HTTP 403 must skip viewer for future writes on d1",
            op_name
        );
        let dl = hub
            .pool()
            .download_file_bytes_pooled(
                std::slice::from_ref(&viewer),
                "p-dl-check",
                PoolScheduleStrategy::Failover,
                10,
                "d1",
                "f1",
            )
            .await
            .expect("viewer must still download bytes on d1 after write 403");
        assert_eq!(dl, b"bytes-from-tok_viewer");
    }

    // HTTP 404 on pooled write wrappers must not poison read_denied_drives or write_denied_drives.
    *state.mode.lock() = StatusCode::NOT_FOUND;
    for op_name in [
        "trash",
        "rename",
        "move",
        "upload_metadata",
        "upload_resumable",
        "create_folder",
    ] {
        let hub = GoogleDriveHub::new_with_base_urls("", 200.0, &base_url, &base_url).unwrap();
        hub.auth().seed_access_token(&viewer.id, "tok_viewer");
        let single = std::slice::from_ref(&viewer);
        let ctx = PoolCallCtx {
            candidates: single,
            pool_key: "p-write-404",
            strategy: PoolScheduleStrategy::Failover,
            cooldown_base_secs: 10,
        };
        let res_is_err = match op_name {
            "trash" => hub
                .pool()
                .trash_file_pooled(
                    single,
                    "p-write-404",
                    PoolScheduleStrategy::Failover,
                    10,
                    "d1",
                    "f404",
                )
                .await
                .is_err(),
            "rename" => hub
                .pool()
                .rename_file_pooled(ctx, "d1", "f404", "new.mkv")
                .await
                .is_err(),
            "move" => hub
                .pool()
                .move_file_parent_pooled(ctx, "d1", "f404", "p0", "p1")
                .await
                .is_err(),
            "upload_metadata" => hub
                .pool()
                .upload_metadata_file_pooled(
                    ctx,
                    UploadFileRequest {
                        drive_id: "d1",
                        parent_id: "p0",
                        existing_file_id: None,
                        file_name: "a.nfo",
                    },
                    b"hi",
                )
                .await
                .is_err(),
            "upload_resumable" => hub
                .pool()
                .upload_file_resumable_pooled(
                    ctx,
                    UploadFileRequest {
                        drive_id: "d1",
                        parent_id: "p0",
                        existing_file_id: None,
                        file_name: "up.bin",
                    },
                    &upload_src,
                )
                .await
                .is_err(),
            "create_folder" => hub
                .pool()
                .create_folder_pooled(ctx, "d1", "p0", "Sub")
                .await
                .is_err(),
            _ => unreachable!(),
        };
        assert!(res_is_err, "op {} expected 404 error", op_name);
        let snap = hub
            .pool()
            .get_account_health_snapshots(single)
            .pop()
            .unwrap();
        assert!(snap.denied_drives.is_empty());
        assert_eq!(
            hub.pool()
                .select_from_pool(
                    "p-check",
                    PoolScheduleStrategy::Failover,
                    single,
                    "d1",
                    &empty,
                    false
                )
                .unwrap()
                .id,
            "viewer"
        );
        assert_eq!(
            hub.pool()
                .select_from_pool(
                    "p-check",
                    PoolScheduleStrategy::Failover,
                    single,
                    "d1",
                    &empty,
                    true
                )
                .unwrap()
                .id,
            "viewer",
            "op {} HTTP 404 must not poison write eligibility",
            op_name
        );
    }
}

#[tokio::test]
async fn test_pool_cooldown_gate_select_execute_and_deadline_preservation() {
    use crate::gdrive::pool::PooledCallOptions;

    let hub = GoogleDriveHub::new("", 100.0).unwrap();
    let a1 = make_acc("cool-a1", false);
    let a2 = make_acc("cool-a2", false);
    let candidates = vec![a1.clone(), a2.clone()];
    let empty = HashSet::new();

    // Server Retry-After deadline must not be shortened by a smaller local cooldown
    hub.inner
        .apply_retry_after_cooldown(&a1.id, Duration::from_secs(120));
    let before = hub.account_cooldown_until(&a1.id).unwrap();
    hub.pool()
        .record_pool_error(&a1.id, "drv1", PoolErrorKind::RateLimited, 5, "HTTP 429");
    let after = hub.account_cooldown_until(&a1.id).unwrap();
    assert!(
        after >= before,
        "record_pool_error must preserve longer server Retry-After deadline"
    );

    // Put a2 into long cooldown as well -> select_from_pool returns None
    hub.pool()
        .record_pool_error(&a2.id, "drv1", PoolErrorKind::RateLimited, 60, "HTTP 429");
    assert!(
        hub.pool()
            .select_from_pool(
                "pool-cool-gate",
                PoolScheduleStrategy::Failover,
                &candidates,
                "drv1",
                &empty,
                false
            )
            .is_none(),
        "select_from_pool must return None when all accounts are cooling"
    );

    // execute_pooled fails fast without dispatching when all cooldowns exceed max wait
    hub.pool()
        .set_max_pool_cooldown_wait(Duration::from_millis(200));
    let dispatched = Arc::new(AtomicUsize::new(0));
    let dispatched_cb = dispatched.clone();
    let err = hub
        .pool()
        .execute_pooled::<String, _, _>(
            &candidates,
            PooledCallOptions {
                pool_key: "pool-cool-gate",
                strategy: PoolScheduleStrategy::Failover,
                cooldown_base_secs: 60,
                drive_id: "drv1",
                max_attempt_cap: 5,
                require_writable: false,
                record_drive_denied: true,
                empty_pool_msg: "empty",
                download_quota_file_id: None,
                control: None,
            },
            move |acc| {
                let c = dispatched_cb.clone();
                async move {
                    c.fetch_add(1, Ordering::SeqCst);
                    Ok(acc.id)
                }
            },
        )
        .await
        .expect_err("execute_pooled must fail fast when all cooldowns exceed wait budget");
    assert_eq!(
        crate::gdrive::classify_error(&err.to_string()),
        PoolErrorKind::RateLimited
    );
    assert_eq!(
        dispatched.load(Ordering::SeqCst),
        0,
        "cooling accounts must not be dispatched before cooldown expires"
    );

    // When earliest cooldown is within wait budget, execute_pooled waits until expiry then dispatches
    hub.reset_accounts_health(&[a1.id.clone(), a2.id.clone()]);
    hub.inner
        .apply_retry_after_cooldown(&a1.id, Duration::from_millis(120));
    hub.inner
        .apply_retry_after_cooldown(&a2.id, Duration::from_secs(60));
    let deadline_a1 = hub.account_cooldown_until(&a1.id).unwrap();
    let dispatched_at = Arc::new(Mutex::new(None::<Instant>));
    let dispatched_at_cb = dispatched_at.clone();

    let picked = hub
        .pool()
        .execute_pooled(
            &candidates,
            PooledCallOptions {
                pool_key: "pool-cool-wait",
                strategy: PoolScheduleStrategy::Failover,
                cooldown_base_secs: 5,
                drive_id: "drv1",
                max_attempt_cap: 5,
                require_writable: false,
                record_drive_denied: true,
                empty_pool_msg: "empty",
                download_quota_file_id: None,
                control: None,
            },
            move |acc| {
                let slot = dispatched_at_cb.clone();
                async move {
                    *slot.lock() = Some(Instant::now());
                    Ok(acc.id)
                }
            },
        )
        .await
        .expect("execute_pooled should wait for short cooldown and succeed");
    assert_eq!(picked, a1.id);
    let actual_dispatch = dispatched_at.lock().expect("dispatch timestamp recorded");
    assert!(
        actual_dispatch >= deadline_a1,
        "request must not dispatch before account cooldown_until expires"
    );
}

#[tokio::test]
async fn test_execute_pooled_bounds_rate_limit_failover_amplification() {
    use crate::gdrive::pool::{PooledCallOptions, MAX_RATE_LIMIT_FAILOVER_HITS};

    let hub = GoogleDriveHub::new("", 100.0).unwrap();
    let candidates: Vec<_> = (1..=5)
        .map(|i| make_acc(&format!("amp-a{}", i), false))
        .collect();
    let tried = Arc::new(Mutex::new(Vec::<String>::new()));
    let tried_cb = tried.clone();

    let err = hub
        .pool()
        .execute_pooled::<String, _, _>(
            &candidates,
            PooledCallOptions {
                pool_key: "pool-amp",
                strategy: PoolScheduleStrategy::RoundRobin,
                cooldown_base_secs: 30,
                drive_id: "drv1",
                max_attempt_cap: 5,
                require_writable: false,
                record_drive_denied: true,
                empty_pool_msg: "empty",
                download_quota_file_id: None,
                control: None,
            },
            move |acc| {
                let t = tried_cb.clone();
                async move {
                    t.lock().push(acc.id);
                    Err(anyhow!("Google Drive API max retries exceeded (HTTP 429)"))
                }
            },
        )
        .await
        .expect_err("all-429 pool must fail");
    assert_eq!(
        crate::gdrive::classify_error(&err.to_string()),
        PoolErrorKind::RateLimited
    );
    assert_eq!(
        tried.lock().len(),
        MAX_RATE_LIMIT_FAILOVER_HITS,
        "outer pool failover must cap RateLimited retries at {}",
        MAX_RATE_LIMIT_FAILOVER_HITS
    );
}

#[tokio::test]
async fn test_pull_full_drive_tree_pooled_propagates_shard_init_429_without_fallback() {
    use axum::extract::Query;
    use axum::http::StatusCode as AxumStatus;
    use axum::routing::get;
    use std::collections::HashMap as StdHashMap;

    let probe_hits = Arc::new(AtomicUsize::new(0));
    let probe_hits_srv = probe_hits.clone();
    let fallback_hits = Arc::new(AtomicUsize::new(0));
    let fallback_hits_srv = fallback_hits.clone();

    let router = axum::Router::new()
        .route(
            "/drive/v3/changes/startPageToken",
            get(|| async { (AxumStatus::OK, r#"{"startPageToken":"tok-init-429"}"#) }),
        )
        .route(
            "/drive/v3/files",
            get(move |Query(params): Query<StdHashMap<String, String>>| {
                let probes = probe_hits_srv.clone();
                let fallbacks = fallback_hits_srv.clone();
                async move {
                    if params.contains_key("orderBy") {
                        probes.fetch_add(1, Ordering::SeqCst);
                        (
                            AxumStatus::TOO_MANY_REQUESTS,
                            r#"{"error":{"message":"rateLimitExceeded"}}"#,
                        )
                    } else {
                        fallbacks.fetch_add(1, Ordering::SeqCst);
                        (AxumStatus::OK, r#"{"files":[]}"#)
                    }
                }
            }),
        );

    let base_url = spawn_axum_mock_server(router).await;
    let hub = GoogleDriveHub::new_with_base_urls("", 100.0, &base_url, &base_url).unwrap();
    hub.set_test_retry_backoff_ms(1);

    let mut acc = make_acc("tree-429-1", false);
    acc.qps_limit = Some(100.0);
    hub.seed_test_access_token(&acc.id, "tok");

    let err = hub
        .tree()
        .pull_full_drive_tree_pooled(
            &acc,
            std::slice::from_ref(&acc),
            ShardedPullConfig {
                pool_key: "pool-tree-429".to_string(),
                drive_id: "drv-shared-1".to_string(),
                is_team_drive: true,
                strategy: PoolScheduleStrategy::Failover,
                plan: PooledPullPlan {
                    fixed_workers: 4,
                    max_streams: 4,
                    calibrate: false,
                },
                cooldown_base_secs: 30,
                control: None,
            },
            ShardedPullCallbacks {
                on_progress: |_, _, _, _| {},
                on_calibration_log: |_| {},
            },
        )
        .await
        .expect_err("429 during shard init must propagate instead of falling back");
    assert_eq!(
        crate::gdrive::classify_error(&err.to_string()),
        PoolErrorKind::RateLimited
    );
    assert!(probe_hits.load(Ordering::SeqCst) >= 1);
    assert_eq!(
        fallback_hits.load(Ordering::SeqCst),
        0,
        "pull_single_stream_fallback must not be called when shard init fails with 429"
    );
}

#[tokio::test]
async fn test_write_not_found_bounded_non_poisoning_failover() {
    use crate::gdrive::pool::PooledCallOptions;

    let hub = GoogleDriveHub::new("", 20.0).unwrap();
    let a1 = make_acc("w404-a1", false);
    let a2 = make_acc("w404-a2", false);
    let a3 = make_acc("w404-a3", false);
    let candidates = vec![a1.clone(), a2.clone(), a3.clone()];

    // When the first writable account gets HTTP 404, execute_pooled tries a second candidate
    // and succeeds without poisoning the first account's drive denial state.
    let attempts = std::sync::Arc::new(parking_lot::Mutex::new(Vec::<String>::new()));
    let attempts_clone = attempts.clone();
    let ok = hub
        .pool()
        .execute_pooled(
            &candidates,
            PooledCallOptions {
                pool_key: "p-write-404-recover",
                strategy: PoolScheduleStrategy::Failover,
                cooldown_base_secs: 10,
                drive_id: "d1",
                max_attempt_cap: 4,
                require_writable: true,
                record_drive_denied: true,
                empty_pool_msg: "no writable",
                download_quota_file_id: None,
                control: None,
            },
            move |acc| {
                let attempts_clone = attempts_clone.clone();
                async move {
                    attempts_clone.lock().push(acc.id.clone());
                    if acc.id == "w404-a1" {
                        anyhow::bail!("Google Drive API 返回错误 (HTTP 404)：teamDriveFileNotFound")
                    }
                    Ok(acc.id)
                }
            },
        )
        .await
        .unwrap();
    assert_eq!(ok, "w404-a2");
    assert_eq!(*attempts.lock(), vec!["w404-a1", "w404-a2"]);
    let empty = HashSet::new();
    assert_eq!(
        hub.pool()
            .select_from_pool(
                "p-write-404-check",
                PoolScheduleStrategy::Failover,
                std::slice::from_ref(&a1),
                "d1",
                &empty,
                true,
            )
            .unwrap()
            .id,
        "w404-a1",
        "write 404 failover must not poison read or write drive denial state"
    );

    // When all candidates return HTTP 404 on write, failover is bounded to 2 candidates.
    let all_404_attempts = std::sync::Arc::new(parking_lot::Mutex::new(Vec::<String>::new()));
    let all_404_clone = all_404_attempts.clone();
    let err: anyhow::Result<()> = hub
        .pool()
        .execute_pooled(
            &candidates,
            PooledCallOptions {
                pool_key: "p-write-404-cap",
                strategy: PoolScheduleStrategy::Failover,
                cooldown_base_secs: 10,
                drive_id: "d1",
                max_attempt_cap: 4,
                require_writable: true,
                record_drive_denied: true,
                empty_pool_msg: "no writable",
                download_quota_file_id: None,
                control: None,
            },
            move |acc| {
                let all_404_clone = all_404_clone.clone();
                async move {
                    all_404_clone.lock().push(acc.id);
                    anyhow::bail!("Google Drive API 返回错误 (HTTP 404)：File not found")
                }
            },
        )
        .await;
    assert!(err.is_err());
    assert_eq!(all_404_attempts.lock().len(), 2);
}

#[tokio::test]
async fn test_mark_success_clears_cooldown_and_single_account_retries_vs_fast_fails() {
    use crate::gdrive::pool::PooledCallOptions;

    let hub = GoogleDriveHub::new("", 100.0).unwrap();
    hub.set_test_retry_backoff_ms(5);
    hub.set_test_rate_limit_cooldown(Duration::from_millis(40));
    hub.pool()
        .set_max_pool_cooldown_wait(Duration::from_millis(500));

    let acc = make_acc("single-a1", false);
    let single = vec![acc.clone()];

    // AccountCallGuard::mark_success clears an already-expired cooldown_until timestamp
    hub.inner
        .apply_retry_after_cooldown(&acc.id, Duration::from_millis(15));
    assert!(hub.account_cooldown_until(&acc.id).is_some());
    tokio::time::sleep(Duration::from_millis(25)).await;
    let guard = hub.pool().begin_account_call(&acc.id);
    guard.mark_success();
    assert!(
        hub.account_cooldown_until(&acc.id).is_none(),
        "mark_success must clear already-expired cooldown_until"
    );

    // Single-account pool retries RateLimited after waiting for bounded cooldown
    let rl_attempts = Arc::new(AtomicUsize::new(0));
    let rl_attempts_cb = rl_attempts.clone();
    let started = Instant::now();
    let rl_ok = hub
        .pool()
        .execute_pooled(
            &single,
            PooledCallOptions {
                pool_key: "single-rl",
                strategy: PoolScheduleStrategy::Failover,
                cooldown_base_secs: 5,
                drive_id: "drv1",
                max_attempt_cap: 5,
                require_writable: false,
                record_drive_denied: true,
                empty_pool_msg: "empty",
                download_quota_file_id: None,
                control: None,
            },
            move |a| {
                let c = rl_attempts_cb.clone();
                async move {
                    if c.fetch_add(1, Ordering::SeqCst) == 0 {
                        Err(anyhow!("HTTP 429 rateLimitExceeded"))
                    } else {
                        Ok(a.id)
                    }
                }
            },
        )
        .await
        .expect("single-account pool should retry RateLimited after cooldown");
    assert_eq!(rl_ok, acc.id);
    assert_eq!(rl_attempts.load(Ordering::SeqCst), 2);
    assert!(
        started.elapsed() >= Duration::from_millis(30),
        "single-account RateLimited retry must wait for cooldown before re-dispatching"
    );
    assert!(
        hub.account_cooldown_until(&acc.id).is_none(),
        "successful retry must clear cooldown_until"
    );

    // Single-account pool retries Transient errors up to bounded attempts
    let tr_attempts = Arc::new(AtomicUsize::new(0));
    let tr_attempts_cb = tr_attempts.clone();
    let tr_ok = hub
        .pool()
        .execute_pooled(
            &single,
            PooledCallOptions {
                pool_key: "single-tr",
                strategy: PoolScheduleStrategy::Failover,
                cooldown_base_secs: 5,
                drive_id: "drv1",
                max_attempt_cap: 5,
                require_writable: false,
                record_drive_denied: true,
                empty_pool_msg: "empty",
                download_quota_file_id: None,
                control: None,
            },
            move |a| {
                let c = tr_attempts_cb.clone();
                async move {
                    if c.fetch_add(1, Ordering::SeqCst) < 2 {
                        Err(anyhow!("Google Drive API hard error HTTP 503"))
                    } else {
                        Ok(a.id)
                    }
                }
            },
        )
        .await
        .expect("single-account pool should recover from transient 503");
    assert_eq!(tr_ok, acc.id);
    assert_eq!(tr_attempts.load(Ordering::SeqCst), 3);

    // Exhausting single-account Transient retries in one pooled call must count as one
    // consecutive failure rather than self-tripping the 3-failure 30s cooldown.
    let exhausted_hits = Arc::new(AtomicUsize::new(0));
    let exhausted_hits_cb = exhausted_hits.clone();
    let exhausted_res = hub
        .pool()
        .execute_pooled::<String, _, _>(
            &single,
            PooledCallOptions {
                pool_key: "single-tr-exhaust",
                strategy: PoolScheduleStrategy::Failover,
                cooldown_base_secs: 5,
                drive_id: "drv1",
                max_attempt_cap: 5,
                require_writable: false,
                record_drive_denied: true,
                empty_pool_msg: "empty",
                download_quota_file_id: None,
                control: None,
            },
            move |_| {
                let c = exhausted_hits_cb.clone();
                async move {
                    c.fetch_add(1, Ordering::SeqCst);
                    Err(anyhow!("Google Drive API hard error HTTP 500"))
                }
            },
        )
        .await;
    assert!(exhausted_res.is_err());
    assert_eq!(exhausted_hits.load(Ordering::SeqCst), 3);
    assert!(
        hub.account_cooldown_until(&acc.id).is_none(),
        "single failed pooled call must not self-trip 30s transient cooldown"
    );
    let immediate_recovery = hub
        .pool()
        .execute_pooled(
            &single,
            PooledCallOptions {
                pool_key: "single-tr-recover",
                strategy: PoolScheduleStrategy::Failover,
                cooldown_base_secs: 5,
                drive_id: "drv1",
                max_attempt_cap: 5,
                require_writable: false,
                record_drive_denied: true,
                empty_pool_msg: "empty",
                download_quota_file_id: None,
                control: None,
            },
            |a| async move { Ok(a.id) },
        )
        .await
        .expect("follow-up call after one failed pooled transient call must recover immediately");
    assert_eq!(immediate_recovery, acc.id);

    // Single-account pool fast-fails on Fatal, AuthDead, DriveDenied, WriteDenied, and DailyQuota
    let fast_fail_cases = [
        ("fatal", "unexpected fatal parse error", false),
        ("auth_dead", "Google Drive API hard error HTTP 401", false),
        (
            "drive_denied",
            "Google Drive API hard error HTTP 403",
            false,
        ),
        ("write_denied", "Google Drive API hard error HTTP 403", true),
        (
            "daily_quota",
            "Google Drive API hard error HTTP 403 dailyLimitExceeded",
            false,
        ),
    ];
    for (label, err_msg, require_writable) in fast_fail_cases {
        hub.reset_accounts_health(std::slice::from_ref(&acc.id));
        let hits = Arc::new(AtomicUsize::new(0));
        let hits_cb = hits.clone();
        let res = hub
            .pool()
            .execute_pooled::<String, _, _>(
                &single,
                PooledCallOptions {
                    pool_key: label,
                    strategy: PoolScheduleStrategy::Failover,
                    cooldown_base_secs: 5,
                    drive_id: "drv1",
                    max_attempt_cap: 5,
                    require_writable,
                    record_drive_denied: true,
                    empty_pool_msg: "empty",
                    download_quota_file_id: None,
                    control: None,
                },
                move |_| {
                    let c = hits_cb.clone();
                    async move {
                        c.fetch_add(1, Ordering::SeqCst);
                        Err(anyhow!("{}", err_msg))
                    }
                },
            )
            .await;
        assert!(res.is_err(), "case {} must fail", label);
        assert_eq!(
            hits.load(Ordering::SeqCst),
            1,
            "case {} must fast-fail after 1 attempt on single-account pool",
            label
        );
    }
}

#[tokio::test]
async fn test_mark_success_does_not_wipe_newer_active_cooldown() {
    let hub = GoogleDriveHub::new("", 100.0).unwrap();
    let acc = make_acc("concurrent-cd-a1", false);
    let single = vec![acc.clone()];

    // Concurrent in-flight 200 OK must not wipe a newer 429 Retry-After cooldown
    let req_a_started = Arc::new(tokio::sync::Notify::new());
    let req_b_cooled = Arc::new(tokio::sync::Notify::new());

    let hub_a = hub.clone();
    let acc_id_a = acc.id.clone();
    let started_a = req_a_started.clone();
    let cooled_a = req_b_cooled.clone();
    let task_a = tokio::spawn(async move {
        let guard_a = hub_a.pool().begin_account_call(&acc_id_a);
        started_a.notify_one();
        cooled_a.notified().await;
        guard_a.mark_success();
    });

    req_a_started.notified().await;
    let guard_b = hub.pool().begin_account_call(&acc.id);
    hub.inner
        .apply_retry_after_cooldown(&acc.id, Duration::from_secs(60));
    guard_b.mark_error();
    hub.pool().record_pool_error(
        &acc.id,
        "drv1",
        PoolErrorKind::RateLimited,
        15,
        "HTTP 429 rateLimitExceeded",
    );
    let active_deadline = hub
        .account_cooldown_until(&acc.id)
        .expect("429 Retry-After must set active cooldown_until");
    req_b_cooled.notify_one();
    task_a.await.unwrap();

    assert_eq!(
        hub.account_cooldown_until(&acc.id),
        Some(active_deadline),
        "older in-flight 200 OK must not wipe newer active 429 cooldown"
    );
    assert!(hub.pool().is_account_cooling(&acc.id));
    assert!(
        hub.pool()
            .select_from_pool(
                "concurrent-cd-pool",
                PoolScheduleStrategy::Failover,
                &single,
                "drv1",
                &HashSet::new(),
                false,
            )
            .is_none(),
        "account with active cooldown must remain unselectable after older 200 OK"
    );

    // Concurrent in-flight 200 OK must not wipe a 3600s DailyQuota cooldown either
    hub.reset_accounts_health(std::slice::from_ref(&acc.id));
    let guard_c = hub.pool().begin_account_call(&acc.id);
    let guard_d = hub.pool().begin_account_call(&acc.id);
    guard_d.mark_error();
    hub.pool().record_pool_error(
        &acc.id,
        "drv1",
        PoolErrorKind::DailyQuota,
        15,
        "HTTP 403 dailyLimitExceeded",
    );
    let daily_deadline = hub
        .account_cooldown_until(&acc.id)
        .expect("DailyQuota must set 3600s cooldown");
    guard_c.mark_success();
    assert_eq!(
        hub.account_cooldown_until(&acc.id),
        Some(daily_deadline),
        "older in-flight 200 OK must not wipe active DailyQuota cooldown"
    );
    assert!(hub.pool().is_account_cooling(&acc.id));

    // Once a cooldown has actually expired, mark_success cleans up the stale timestamp
    hub.reset_accounts_health(std::slice::from_ref(&acc.id));
    hub.inner
        .apply_retry_after_cooldown(&acc.id, Duration::from_millis(20));
    tokio::time::sleep(Duration::from_millis(35)).await;
    let guard_e = hub.pool().begin_account_call(&acc.id);
    guard_e.mark_success();
    assert!(
        hub.account_cooldown_until(&acc.id).is_none(),
        "mark_success must clear expired cooldown_until"
    );
}

#[tokio::test]
async fn test_pooled_streaming_download_to_path_fail_fast_on_429_and_403_rate_limit() {
    use axum::http::{HeaderMap, StatusCode};
    use axum::response::IntoResponse;
    use axum::routing::get;

    let acc1_hits = Arc::new(AtomicUsize::new(0));
    let acc2_hits = Arc::new(AtomicUsize::new(0));
    let fail_mode = Arc::new(Mutex::new(StatusCode::TOO_MANY_REQUESTS));

    let acc1_hits_srv = acc1_hits.clone();
    let acc2_hits_srv = acc2_hits.clone();
    let fail_mode_srv = fail_mode.clone();

    let router = axum::Router::new().route(
        "/drive/v3/files/:id",
        get(move |headers: HeaderMap| {
            let h1 = acc1_hits_srv.clone();
            let h2 = acc2_hits_srv.clone();
            let mode = fail_mode_srv.clone();
            async move {
                let auth = headers
                    .get(axum::http::header::AUTHORIZATION)
                    .and_then(|v| v.to_str().ok())
                    .unwrap_or("");
                if auth == "Bearer tok-a1" {
                    h1.fetch_add(1, Ordering::SeqCst);
                    let status = *mode.lock();
                    let body = r#"{"error":{"message":"rateLimitExceeded"}}"#;
                    return (status, body).into_response();
                }
                h2.fetch_add(1, Ordering::SeqCst);
                (StatusCode::OK, b"streamed-payload-ok".to_vec()).into_response()
            }
        }),
    );

    let base_url = spawn_axum_mock_server(router).await;
    let tmp = tempfile::tempdir().unwrap();

    for (label, status) in [
        ("http_429", StatusCode::TOO_MANY_REQUESTS),
        ("http_403_rate_limit", StatusCode::FORBIDDEN),
    ] {
        *fail_mode.lock() = status;
        acc1_hits.store(0, Ordering::SeqCst);
        acc2_hits.store(0, Ordering::SeqCst);

        let hub = GoogleDriveHub::new_with_base_urls("", 200.0, &base_url, &base_url).unwrap();
        // Large retry backoff proves zero inner backoff sleep occurred on fail-fast failover.
        hub.set_test_retry_backoff_ms(5_000);
        let a1 = make_acc("ff-a1", true);
        let a2 = make_acc("ff-a2", true);
        hub.seed_test_access_token(&a1.id, "tok-a1");
        hub.seed_test_access_token(&a2.id, "tok-a2");
        let pool = vec![a1.clone(), a2.clone()];

        let target = tmp.path().join(format!("{}.nfo", label));
        let started = Instant::now();
        let pool_ctx = PoolCallCtx {
            candidates: &pool,
            pool_key: label,
            strategy: PoolScheduleStrategy::Failover,
            cooldown_base_secs: 60,
        };
        let written = hub
            .pool()
            .download_file_to_path_pooled(pool_ctx, "drv1", "file-1", &target)
            .await
            .expect("multi-account pooled streaming download must fail over to a2");
        let elapsed = started.elapsed();

        assert_eq!(written, b"streamed-payload-ok".len() as u64);
        assert_eq!(std::fs::read(&target).unwrap(), b"streamed-payload-ok");
        assert_eq!(
            acc1_hits.load(Ordering::SeqCst),
            1,
            "{}: throttled account must receive exactly 1 request",
            label
        );
        assert_eq!(acc2_hits.load(Ordering::SeqCst), 1);
        assert!(
            elapsed < Duration::from_secs(2),
            "{}: fail-fast failover must not sleep for inner backoff (took {:?})",
            label,
            elapsed
        );
        assert!(
            hub.pool().is_account_cooling(&a1.id),
            "{}: throttled account must enter PoolState cooldown immediately",
            label
        );

        // Follow-up pooled call sees cooldown immediately and skips a1 without hitting it again.
        let target2 = tmp.path().join(format!("{}_next.nfo", label));
        hub.pool()
            .download_file_to_path_pooled(pool_ctx, "drv1", "file-2", &target2)
            .await
            .expect("follow-up download should route directly to healthy a2");
        assert_eq!(
            acc1_hits.load(Ordering::SeqCst),
            1,
            "{}: cooling account must not be picked again",
            label
        );
        assert_eq!(acc2_hits.load(Ordering::SeqCst), 2);

        let leftover_parts: Vec<_> = std::fs::read_dir(tmp.path())
            .unwrap()
            .filter_map(|e| e.ok())
            .filter(|e| e.file_name().to_string_lossy().ends_with(".part"))
            .collect();
        assert!(
            leftover_parts.is_empty(),
            "{}: no .part files should remain: {:?}",
            label,
            leftover_parts
        );
    }
}

#[tokio::test]
async fn test_pooled_streaming_download_401_refresh_and_midstream_resume_cap() {
    use axum::routing::post;
    use tokio::io::{AsyncReadExt, AsyncWriteExt};

    // Token server for 401 refresh check under fail-fast multi-account policy.
    let token_hits = Arc::new(AtomicUsize::new(0));
    let token_hits_srv = token_hits.clone();
    let token_app = axum::Router::new().route(
        "/token",
        post(move || {
            let hits = token_hits_srv.clone();
            async move {
                hits.fetch_add(1, Ordering::SeqCst);
                axum::Json(serde_json::json!({ "access_token": "fresh-a1", "expires_in": 3600 }))
            }
        }),
    );
    let token_base = spawn_axum_mock_server(token_app).await;

    let payload: Vec<u8> = (0..(16 * 1024)).map(|i| (i % 251) as u8).collect();
    let payload_srv = Arc::new(payload.clone());
    let a1_reqs = Arc::new(AtomicUsize::new(0));
    let a2_reqs = Arc::new(AtomicUsize::new(0));
    let a1_reqs_srv = a1_reqs.clone();
    let a2_reqs_srv = a2_reqs.clone();

    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    tokio::spawn(async move {
        while let Ok((mut stream, _)) = listener.accept().await {
            let p = payload_srv.clone();
            let h1 = a1_reqs_srv.clone();
            let h2 = a2_reqs_srv.clone();
            tokio::spawn(async move {
                let mut buf = [0u8; 4096];
                let n = stream.read(&mut buf).await.unwrap_or(0);
                let head = String::from_utf8_lossy(&buf[..n]);
                let is_midstream = head.contains("/files/midstream");
                let has_range = head
                    .lines()
                    .any(|l| l.to_ascii_lowercase().starts_with("range:"));
                let is_a2 = head.contains("Bearer tok-a2");

                if is_a2 {
                    h2.fetch_add(1, Ordering::SeqCst);
                    let hdr = format!(
                        "HTTP/1.1 200 OK\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
                        p.len()
                    );
                    let _ = stream.write_all(hdr.as_bytes()).await;
                    let _ = stream.write_all(&p).await;
                    let _ = stream.shutdown().await;
                    return;
                }

                h1.fetch_add(1, Ordering::SeqCst);
                if !is_midstream {
                    if !head.contains("Bearer fresh-a1") {
                        let body = r#"{"error":"unauthorized"}"#;
                        let hdr = format!(
                            "HTTP/1.1 401 Unauthorized\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{}",
                            body.len(),
                            body
                        );
                        let _ = stream.write_all(hdr.as_bytes()).await;
                    } else {
                        let hdr = format!(
                            "HTTP/1.1 200 OK\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
                            p.len()
                        );
                        let _ = stream.write_all(hdr.as_bytes()).await;
                        let _ = stream.write_all(&p).await;
                    }
                    let _ = stream.shutdown().await;
                    return;
                }

                // Mid-stream drop on initial request, then 429 on Range resume.
                if !has_range {
                    let hdr = format!(
                        "HTTP/1.1 200 OK\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
                        p.len()
                    );
                    let _ = stream.write_all(hdr.as_bytes()).await;
                    let _ = stream.write_all(&p[..4096]).await;
                } else {
                    let body = r#"{"error":{"message":"rateLimitExceeded"}}"#;
                    let hdr = format!(
                        "HTTP/1.1 429 Too Many Requests\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{}",
                        body.len(),
                        body
                    );
                    let _ = stream.write_all(hdr.as_bytes()).await;
                }
                let _ = stream.shutdown().await;
            });
        }
    });

    let drive_base = format!("http://{}", addr);
    let hub = GoogleDriveHub::new_with_base_urls("", 200.0, &drive_base, &drive_base).unwrap();
    hub.set_test_retry_backoff_ms(5_000);
    hub.set_test_token_uri_override(format!("{}/token", token_base));

    let a1 = make_sa_account_with_token_uri("sa-401-a1", true, String::new());
    let a2 = make_acc("sa-401-a2", true);
    hub.seed_test_access_token(&a1.id, "stale-a1");
    hub.seed_test_access_token(&a2.id, "tok-a2");
    let pool = vec![a1.clone(), a2.clone()];

    let tmp = tempfile::tempdir().unwrap();

    // Expired access token refreshes once with zero sleep under fail-fast policy.
    let target_401 = tmp.path().join("ok_after_401.bin");
    let started = Instant::now();
    let written = hub
        .pool()
        .download_file_to_path_pooled(
            PoolCallCtx {
                candidates: &pool,
                pool_key: "pool-401",
                strategy: PoolScheduleStrategy::Failover,
                cooldown_base_secs: 60,
            },
            "drv1",
            "auth-refresh",
            &target_401,
        )
        .await
        .expect("401 token refresh must succeed under fail-fast policy");
    assert_eq!(written as usize, payload.len());
    assert_eq!(std::fs::read(&target_401).unwrap(), payload);
    assert_eq!(token_hits.load(Ordering::SeqCst), 1);
    assert_eq!(a1_reqs.load(Ordering::SeqCst), 2);
    assert_eq!(a2_reqs.load(Ordering::SeqCst), 0);
    assert!(started.elapsed() < Duration::from_secs(2));
    let snap_a1 = hub
        .pool()
        .get_account_health_snapshots(&pool)
        .into_iter()
        .find(|s| s.account_id == a1.id)
        .unwrap();
    assert_eq!(
        snap_a1.status, "healthy",
        "401 refresh recovery must not mark healthy account as AuthDead"
    );

    // Mid-stream drop followed by 429 on resume returns immediately to execute_pooled.
    a1_reqs.store(0, Ordering::SeqCst);
    a2_reqs.store(0, Ordering::SeqCst);
    let mid_dir = tmp.path().join("midstream");
    let target_mid = mid_dir.join("recovered.bin");
    let mid_started = Instant::now();
    let mid_written = hub
        .pool()
        .download_file_to_path_pooled(
            PoolCallCtx {
                candidates: &pool,
                pool_key: "pool-mid",
                strategy: PoolScheduleStrategy::Failover,
                cooldown_base_secs: 60,
            },
            "drv1",
            "midstream",
            &target_mid,
        )
        .await
        .expect("mid-stream resume 429 must fail over cleanly to a2");
    assert_eq!(mid_written as usize, payload.len());
    assert_eq!(std::fs::read(&target_mid).unwrap(), payload);
    assert_eq!(
        a1_reqs.load(Ordering::SeqCst),
        2,
        "fail-fast mid-stream drop must send at most 1 initial + 1 resume request"
    );
    assert_eq!(a2_reqs.load(Ordering::SeqCst), 1);
    assert!(mid_started.elapsed() < Duration::from_secs(2));
    assert!(hub.pool().is_account_cooling(&a1.id));

    let leftover_parts: Vec<_> = std::fs::read_dir(&mid_dir)
        .unwrap()
        .filter_map(|e| e.ok())
        .filter(|e| e.file_name().to_string_lossy().ends_with(".part"))
        .collect();
    assert!(
        leftover_parts.is_empty(),
        "failed pooled attempt must clean up .part files before failover: {:?}",
        leftover_parts
    );
}

#[tokio::test]
async fn test_pooled_streaming_download_range_fail_fast_on_429() {
    use axum::http::{HeaderMap, StatusCode};
    use axum::response::IntoResponse;
    use axum::routing::get;

    let acc1_hits = Arc::new(AtomicUsize::new(0));
    let acc2_hits = Arc::new(AtomicUsize::new(0));
    let seen_ranges = Arc::new(Mutex::new(Vec::<String>::new()));

    let h1 = acc1_hits.clone();
    let h2 = acc2_hits.clone();
    let ranges_srv = seen_ranges.clone();

    let router = axum::Router::new().route(
        "/drive/v3/files/:id",
        get(move |headers: HeaderMap| {
            let h1 = h1.clone();
            let h2 = h2.clone();
            let ranges = ranges_srv.clone();
            async move {
                if let Some(r) = headers
                    .get(axum::http::header::RANGE)
                    .and_then(|v| v.to_str().ok())
                {
                    ranges.lock().push(r.to_string());
                }
                let auth = headers
                    .get(axum::http::header::AUTHORIZATION)
                    .and_then(|v| v.to_str().ok())
                    .unwrap_or("");
                if auth == "Bearer tok-r1" {
                    h1.fetch_add(1, Ordering::SeqCst);
                    return (
                        StatusCode::TOO_MANY_REQUESTS,
                        r#"{"error":{"message":"rateLimitExceeded"}}"#,
                    )
                        .into_response();
                }
                h2.fetch_add(1, Ordering::SeqCst);
                (StatusCode::PARTIAL_CONTENT, b"0123456789abcdef".to_vec()).into_response()
            }
        }),
    );

    let base_url = spawn_axum_mock_server(router).await;
    let hub = GoogleDriveHub::new_with_base_urls("", 200.0, &base_url, &base_url).unwrap();
    hub.set_test_retry_backoff_ms(5_000);

    let a1 = make_acc("rng-a1", true);
    let a2 = make_acc("rng-a2", true);
    hub.seed_test_access_token(&a1.id, "tok-r1");
    hub.seed_test_access_token(&a2.id, "tok-r2");
    let pool = vec![a1.clone(), a2.clone()];

    let started = Instant::now();
    let resp = hub
        .pool()
        .download_file_stream_pooled_range(
            PoolCallCtx {
                candidates: &pool,
                pool_key: "pool-range",
                strategy: PoolScheduleStrategy::Failover,
                cooldown_base_secs: 60,
            },
            "drv1",
            "file-rng",
            Some("bytes=0-15"),
        )
        .await
        .expect("range stream must fail over to a2 after single 429 on a1");
    let elapsed = started.elapsed();

    assert_eq!(resp.status(), reqwest::StatusCode::PARTIAL_CONTENT);
    assert_eq!(resp.bytes().await.unwrap().as_ref(), b"0123456789abcdef");
    assert_eq!(acc1_hits.load(Ordering::SeqCst), 1);
    assert_eq!(acc2_hits.load(Ordering::SeqCst), 1);
    assert_eq!(
        *seen_ranges.lock(),
        vec!["bytes=0-15".to_string(), "bytes=0-15".to_string()]
    );
    assert!(elapsed < Duration::from_secs(2));
    assert!(hub.pool().is_account_cooling(&a1.id));
}

#[tokio::test]
async fn test_single_account_and_direct_streaming_download_retain_full_retries() {
    use axum::extract::Path as AxumPath;
    use axum::http::StatusCode;
    use axum::response::IntoResponse;
    use axum::routing::get;

    let rl_hits = Arc::new(AtomicUsize::new(0));
    let err_5xx_hits = Arc::new(AtomicUsize::new(0));
    let rl_srv = rl_hits.clone();
    let err_5xx_srv = err_5xx_hits.clone();

    let router = axum::Router::new().route(
        "/drive/v3/files/:id",
        get(move |AxumPath(id): AxumPath<String>| {
            let rl = rl_srv.clone();
            let s5 = err_5xx_srv.clone();
            async move {
                if id == "f-single-429" {
                    let n = rl.fetch_add(1, Ordering::SeqCst);
                    if n < 2 {
                        return (
                            StatusCode::TOO_MANY_REQUESTS,
                            r#"{"error":{"message":"rateLimitExceeded"}}"#,
                        )
                            .into_response();
                    }
                    return (StatusCode::OK, b"recovered-429".to_vec()).into_response();
                }
                let n = s5.fetch_add(1, Ordering::SeqCst);
                if n < 3 {
                    return (StatusCode::SERVICE_UNAVAILABLE, "transient 503").into_response();
                }
                (StatusCode::OK, b"recovered-503".to_vec()).into_response()
            }
        }),
    );

    let base_url = spawn_axum_mock_server(router).await;
    let hub = GoogleDriveHub::new_with_base_urls("", 200.0, &base_url, &base_url).unwrap();
    hub.set_test_retry_backoff_ms(5);

    let acc = make_acc("solo-a1", true);
    hub.seed_test_access_token(&acc.id, "tok-solo");
    let tmp = tempfile::tempdir().unwrap();

    // Single-account pooled call keeps full inner retries on HTTP 429.
    let target_429 = tmp.path().join("single_429.nfo");
    let bytes_429 = hub
        .pool()
        .download_file_to_path_pooled(
            PoolCallCtx {
                candidates: std::slice::from_ref(&acc),
                pool_key: "pool-solo",
                strategy: PoolScheduleStrategy::Failover,
                cooldown_base_secs: 60,
            },
            "drv1",
            "f-single-429",
            &target_429,
        )
        .await
        .expect("single-account pooled streaming download must retain inner retries");
    assert_eq!(bytes_429, b"recovered-429".len() as u64);
    assert_eq!(std::fs::read(&target_429).unwrap(), b"recovered-429");
    assert_eq!(rl_hits.load(Ordering::SeqCst), 3);

    // Direct download_file_to_path retains full TRANSFER_MAX_RETRIES (4) attempts on HTTP 503.
    let target_503 = tmp.path().join("direct_503.nfo");
    let bytes_503 = hub
        .drive()
        .download_file_to_path(&acc, "f-direct-503", &target_503)
        .await
        .expect("direct download_file_to_path must succeed on 4th attempt");
    assert_eq!(bytes_503, b"recovered-503".len() as u64);
    assert_eq!(std::fs::read(&target_503).unwrap(), b"recovered-503");
    assert_eq!(err_5xx_hits.load(Ordering::SeqCst), 4);
}

#[tokio::test]
async fn test_pooled_single_shot_transfers_recover_from_401_without_marking_auth_dead() {
    use axum::http::{HeaderMap, StatusCode};
    use axum::response::IntoResponse;
    use axum::routing::{get, post};

    let token_hits = Arc::new(AtomicUsize::new(0));
    let token_hits_srv = token_hits.clone();
    let router = axum::Router::new()
        .route(
            "/token",
            post(move || {
                let hits = token_hits_srv.clone();
                async move {
                    let n = hits.fetch_add(1, Ordering::SeqCst) + 1;
                    axum::Json(serde_json::json!({
                        "access_token": format!("fresh-pool-tok-{}", n),
                        "expires_in": 3600
                    }))
                }
            }),
        )
        .route(
            "/drive/v3/files/:id",
            get(|headers: HeaderMap| async move {
                let auth = headers
                    .get(axum::http::header::AUTHORIZATION)
                    .and_then(|v| v.to_str().ok())
                    .unwrap_or("");
                if !auth.starts_with("Bearer fresh-pool-tok-") {
                    return (
                        StatusCode::UNAUTHORIZED,
                        r#"{"error":{"code":401,"message":"Invalid Credentials"}}"#,
                    )
                        .into_response();
                }
                (StatusCode::OK, b"pooled-bytes-ok".to_vec()).into_response()
            }),
        )
        .route(
            "/upload/drive/v3/files",
            post(|headers: HeaderMap| async move {
                let auth = headers
                    .get(axum::http::header::AUTHORIZATION)
                    .and_then(|v| v.to_str().ok())
                    .unwrap_or("");
                if !auth.starts_with("Bearer fresh-pool-tok-") {
                    return (
                        StatusCode::UNAUTHORIZED,
                        r#"{"error":{"code":401,"message":"Invalid Credentials"}}"#,
                    )
                        .into_response();
                }
                (
                    StatusCode::OK,
                    r#"{"id":"up-401-ok","name":"a.nfo","parents":["p1"],"mimeType":"text/plain","size":"4"}"#,
                )
                    .into_response()
            }),
        );

    let base_url = spawn_axum_mock_server(router).await;
    let hub = GoogleDriveHub::new_with_base_urls("", 100.0, &base_url, &base_url).unwrap();
    hub.set_test_retry_backoff_ms(1);
    hub.set_test_token_uri_override(format!("{}/token", base_url));

    let acc = make_sa_account_with_token_uri("pool-401-sa", false, String::new());
    hub.seed_test_access_token(&acc.id, "expired-pool-tok");

    let dl = hub
        .pool()
        .download_file_bytes_pooled(
            std::slice::from_ref(&acc),
            "pool-dl-401-check",
            PoolScheduleStrategy::Failover,
            30,
            "drv1",
            "file-1",
        )
        .await
        .expect("download_file_bytes_pooled must recover from single 401");
    assert_eq!(dl, b"pooled-bytes-ok");

    hub.seed_test_access_token(&acc.id, "expired-pool-tok-2");
    let up = hub
        .pool()
        .upload_metadata_file_pooled(
            PoolCallCtx {
                candidates: std::slice::from_ref(&acc),
                pool_key: "pool-up-401-check",
                strategy: PoolScheduleStrategy::Failover,
                cooldown_base_secs: 30,
            },
            UploadFileRequest {
                drive_id: "drv1",
                parent_id: "p1",
                existing_file_id: None,
                file_name: "a.nfo",
            },
            b"meta",
        )
        .await
        .expect("upload_metadata_file_pooled must recover from single 401");
    assert_eq!(up.id, "up-401-ok");
    assert_eq!(token_hits.load(Ordering::SeqCst), 2);

    let snap = hub
        .pool()
        .get_account_health_snapshots(std::slice::from_ref(&acc))
        .pop()
        .unwrap();
    assert_eq!(snap.status, "healthy");
    assert!(snap.dead_reason.is_none());
}

#[tokio::test]
async fn test_pooled_read_wrappers_missing_item_404_caps_at_two_attempts_and_does_not_poison() {
    use axum::http::StatusCode;
    use axum::response::IntoResponse;
    use axum::routing::get;

    let hits = Arc::new(AtomicUsize::new(0));
    let hits_files = hits.clone();
    let hits_item = hits.clone();

    let router = axum::Router::new()
        .route(
            "/drive/v3/files",
            get(move || {
                let h = hits_files.clone();
                async move {
                    h.fetch_add(1, Ordering::SeqCst);
                    (
                        StatusCode::NOT_FOUND,
                        r#"{"error":{"code":404,"message":"File not found"}}"#,
                    )
                        .into_response()
                }
            }),
        )
        .route(
            "/drive/v3/files/:id",
            get(move || {
                let h = hits_item.clone();
                async move {
                    h.fetch_add(1, Ordering::SeqCst);
                    (
                        StatusCode::NOT_FOUND,
                        r#"{"error":{"code":404,"message":"File not found"}}"#,
                    )
                        .into_response()
                }
            }),
        );

    let base_url = spawn_axum_mock_server(router).await;
    let accounts: Vec<GoogleAccount> = (1..=5)
        .map(|i| make_acc(&format!("sa-404-{}", i), true))
        .collect();
    let tmp = tempfile::tempdir().unwrap();

    for op_name in [
        "download_bytes",
        "download_to_path",
        "download_stream_range",
        "list_live_children",
        "has_any_live_child",
    ] {
        hits.store(0, Ordering::SeqCst);
        let hub = GoogleDriveHub::new_with_base_urls("", 200.0, &base_url, &base_url).unwrap();
        for acc in &accounts {
            hub.seed_test_access_token(&acc.id, &format!("tok-{}", acc.id));
        }
        let ctx = PoolCallCtx {
            candidates: &accounts,
            pool_key: "pool-read-404",
            strategy: PoolScheduleStrategy::Failover,
            cooldown_base_secs: 15,
        };
        let target = tmp.path().join(format!("{}.bin", op_name));
        let is_err = match op_name {
            "download_bytes" => hub
                .pool()
                .download_file_bytes_pooled(
                    &accounts,
                    "pool-read-404",
                    PoolScheduleStrategy::Failover,
                    15,
                    "drv-1",
                    "missing-file",
                )
                .await
                .is_err(),
            "download_to_path" => hub
                .pool()
                .download_file_to_path_pooled(ctx, "drv-1", "missing-file", &target)
                .await
                .is_err(),
            "download_stream_range" => hub
                .pool()
                .download_file_stream_pooled_range(ctx, "drv-1", "missing-file", Some("bytes=0-15"))
                .await
                .is_err(),
            "list_live_children" => hub
                .pool()
                .list_live_folder_children_pooled(ctx, "drv-1", true, "missing-folder")
                .await
                .is_err(),
            "has_any_live_child" => hub
                .pool()
                .has_any_live_child_pooled(ctx, "drv-1", true, "missing-folder")
                .await
                .is_err(),
            _ => unreachable!(),
        };
        assert!(is_err, "op {} must fail on missing item 404", op_name);
        assert_eq!(
            hits.load(Ordering::SeqCst),
            2,
            "op {} must try at most 2 accounts to confirm missing item 404",
            op_name
        );
        let snaps = hub.pool().get_account_health_snapshots(&accounts);
        for snap in snaps {
            assert!(
                snap.denied_drives.is_empty(),
                "op {} must not populate denied_drives for {}",
                op_name,
                snap.account_id
            );
            assert_eq!(
                snap.status, "healthy",
                "op {} must leave {} healthy",
                op_name, snap.account_id
            );
        }
    }
}

#[tokio::test]
async fn test_pooled_read_404_failover_marks_only_first_account_restricted_until_expiry_or_reset() {
    use axum::http::{HeaderMap, StatusCode};
    use axum::response::IntoResponse;
    use axum::routing::get;

    let router = axum::Router::new().route(
        "/drive/v3/files/:id",
        get(|headers: HeaderMap| async move {
            let auth = headers
                .get(axum::http::header::AUTHORIZATION)
                .and_then(|v| v.to_str().ok())
                .unwrap_or_default();
            if auth == "Bearer tok-a1" {
                return (
                    StatusCode::NOT_FOUND,
                    r#"{"error":{"code":404,"message":"File not found"}}"#,
                )
                    .into_response();
            }
            (StatusCode::OK, b"peer-confirmed-bytes".to_vec()).into_response()
        }),
    );

    let base_url = spawn_axum_mock_server(router).await;
    let hub = GoogleDriveHub::new_with_base_urls("", 200.0, &base_url, &base_url).unwrap();
    let a1 = make_acc("a1", true);
    let a2 = make_acc("a2", true);
    let a3 = make_acc("a3", true);
    let accounts = vec![a1.clone(), a2.clone(), a3.clone()];
    for acc in &accounts {
        hub.seed_test_access_token(&acc.id, &format!("tok-{}", acc.id));
    }

    let bytes = hub
        .pool()
        .download_file_bytes_pooled(
            &accounts,
            "pool-peer-confirm",
            PoolScheduleStrategy::Failover,
            15,
            "drv-shared",
            "existing-file",
        )
        .await
        .expect("peer account must succeed after first account 404");
    assert_eq!(bytes, b"peer-confirmed-bytes");

    let snaps = hub.pool().get_account_health_snapshots(&accounts);
    let s1 = snaps.iter().find(|s| s.account_id == "a1").unwrap();
    let s2 = snaps.iter().find(|s| s.account_id == "a2").unwrap();
    let s3 = snaps.iter().find(|s| s.account_id == "a3").unwrap();
    assert_eq!(s1.status, "restricted");
    assert_eq!(s1.denied_drives, vec!["drv-shared".to_string()]);
    assert_eq!(s2.status, "healthy");
    assert!(s2.denied_drives.is_empty());
    assert_eq!(s3.status, "healthy");
    assert!(s3.denied_drives.is_empty());

    // Manual reset clears denied_drives and restores healthy status immediately.
    hub.reset_accounts_health(&["a1".to_string()]);
    let snaps_after_reset = hub.pool().get_account_health_snapshots(&accounts);
    let s1_reset = snaps_after_reset
        .iter()
        .find(|s| s.account_id == "a1")
        .unwrap();
    assert_eq!(s1_reset.status, "healthy");
    assert!(s1_reset.denied_drives.is_empty());

    // TTL expiry also restores status from restricted back to healthy.
    hub.seed_test_access_token(&a1.id, "tok-a1");
    hub.pool().set_drive_denial_ttl(Duration::from_secs(60));
    let _ = hub
        .pool()
        .download_file_bytes_pooled(
            &accounts,
            "pool-peer-confirm",
            PoolScheduleStrategy::Failover,
            15,
            "drv-shared",
            "existing-file",
        )
        .await
        .unwrap();
    let s1_restricted = hub
        .pool()
        .get_account_health_snapshots(std::slice::from_ref(&a1))
        .pop()
        .unwrap();
    assert_eq!(s1_restricted.status, "restricted");

    hub.advance_clock(Duration::from_secs(61));
    let s1_expired = hub
        .pool()
        .get_account_health_snapshots(std::slice::from_ref(&a1))
        .pop()
        .unwrap();
    assert_eq!(s1_expired.status, "healthy");
    assert!(s1_expired.denied_drives.is_empty());
}

#[tokio::test]
async fn test_probe_account_drive_role_treats_drive_404_as_no_access() {
    use axum::http::StatusCode;
    use axum::response::IntoResponse;
    use axum::routing::get;

    let router = axum::Router::new().route(
        "/drive/v3/drives/:id",
        get(|| async {
            (
                StatusCode::NOT_FOUND,
                r#"{"error":{"code":404,"message":"Shared drive not found: teamDriveFileNotFound"}}"#,
            )
                .into_response()
        }),
    );

    let base_url = spawn_axum_mock_server(router).await;
    let hub = GoogleDriveHub::new_with_base_urls("", 200.0, &base_url, &base_url).unwrap();
    let acc = make_acc("probe-404", true);
    hub.seed_test_access_token(&acc.id, "tok-probe");

    let role = hub
        .drive()
        .probe_account_drive_role(&acc, "drv-removed", true)
        .await;
    assert_eq!(role.role, "no_access");
    assert!(!role.can_read);
}

#[tokio::test]
async fn test_execute_pooled_cooldown_wait_and_mark_success_honor_offset_clock() {
    let hub = GoogleDriveHub::new("", 200.0).unwrap();
    hub.advance_clock(Duration::from_secs(61));
    hub.pool()
        .set_max_pool_cooldown_wait(Duration::from_secs(5));

    let acc = make_acc("acc-offset", true);
    let candidates = vec![acc.clone()];

    // Verify AccountCallGuard::mark_success clears a cooldown expired via advance_clock.
    let guard = hub.pool().begin_account_call(&acc.id);
    hub.inner
        .apply_retry_after_cooldown(&acc.id, Duration::from_secs(30));
    assert!(hub.account_cooldown_until(&acc.id).is_some());
    hub.advance_clock(Duration::from_secs(31));
    guard.mark_success();
    assert!(
        hub.account_cooldown_until(&acc.id).is_none(),
        "mark_success must clear cooldown_until expired in the offset clock domain"
    );

    // Verify execute_pooled sleeps only for `remaining` (not `clock_offset_ns + remaining`).
    hub.inner
        .apply_retry_after_cooldown(&acc.id, Duration::from_millis(20));
    let attempts = Arc::new(AtomicUsize::new(0));
    let attempts_c = Arc::clone(&attempts);
    let result: String = tokio::time::timeout(
        Duration::from_secs(3),
        hub.pool().execute_pooled(
            &candidates,
            crate::gdrive::pool::PooledCallOptions {
                pool_key: "offset-clock-pool",
                strategy: PoolScheduleStrategy::Failover,
                cooldown_base_secs: 5,
                drive_id: "drv-offset",
                max_attempt_cap: 3,
                require_writable: false,
                record_drive_denied: false,
                empty_pool_msg: "no account",
                download_quota_file_id: None,
                control: None,
            },
            move |_acc| {
                let attempts_c = Arc::clone(&attempts_c);
                async move {
                    attempts_c.fetch_add(1, Ordering::SeqCst);
                    Ok::<_, anyhow::Error>("ok".to_string())
                }
            },
        ),
    )
    .await
    .expect("execute_pooled must not hang for clock_offset_ns after advance_clock")
    .unwrap();

    assert_eq!(result, "ok");
    assert_eq!(attempts.load(Ordering::SeqCst), 1);
}
