use super::super::*;
use super::*;
use crate::db::Database;
use crate::models::*;
use std::collections::HashMap;

#[test]
fn test_smart_batch_rename_episode_regex_and_conflict_detection() {
    let items = vec![
        FmBatchRenameItemInput {
            id: "1".into(),
            name: "[LoliHouse] 葬送的芙莉莲 - 01 [1080p].mkv".into(),
            is_dir: false,
            parent_id: "p1".into(),
        },
        FmBatchRenameItemInput {
            id: "2".into(),
            name: "[LoliHouse] 葬送的芙莉莲 - 02 [1080p].mkv".into(),
            is_dir: false,
            parent_id: "p1".into(),
        },
    ];
    let mut siblings = HashMap::new();
    siblings.insert(
        "p1".to_string(),
        items.iter().map(|i| i.name.clone()).collect(),
    );

    // 1. Episode template formatting with season & offset
    let rule_ep = FmBatchRenameRule {
        mode: "episode".into(),
        find: String::new(),
        replace: String::new(),
        use_regex: false,
        case_sensitive: false,
        include_ext: false,
        prefix: String::new(),
        suffix: String::new(),
        trim_start: 0,
        trim_end: 0,
        title: "葬送的芙莉莲".into(),
        season: Some(1),
        ep_offset: 0,
        ep_pad: 2,
        keep_tags: true,
        start_num: 1,
        step: 1,
        template: "{title} S{season}E{ep}{tags}{ext}".into(),
        template_tokens: Vec::new(),
        field_overrides: Default::default(),
    };
    let rows = compute_batch_rename_preview(&items, &rule_ep, &siblings).unwrap();
    assert_eq!(rows[0].new_name, "葬送的芙莉莲 S01E01 [1080p].mkv");
    assert_eq!(rows[1].new_name, "葬送的芙莉莲 S01E02 [1080p].mkv");
    assert!(rows.iter().all(|r| r.conflict.is_none() && r.changed));

    // 2. Duplicate target collision must be flagged
    let rule_dup = FmBatchRenameRule {
        mode: "sequence".into(),
        template: "SameName{ext}".into(),
        ..rule_ep.clone()
    };
    let dup_rows = compute_batch_rename_preview(&items, &rule_dup, &siblings).unwrap();
    assert!(dup_rows.iter().all(|r| r.conflict.is_some()));

    // 3. Regex find & replace
    let rule_re = FmBatchRenameRule {
        mode: "replace".into(),
        find: r"^\[LoliHouse\]\s*".into(),
        replace: "".into(),
        use_regex: true,
        ..rule_ep
    };
    let re_rows = compute_batch_rename_preview(&items, &rule_re, &siblings).unwrap();
    assert_eq!(re_rows[0].new_name, "葬送的芙莉莲 - 01 [1080p].mkv");
}

#[tokio::test]
async fn test_local_batch_rename_rolls_back_temp_files_on_phase_two_collision() {
    let tmp = tempfile::tempdir().unwrap();
    let data_dir = tmp.path().join("data");
    let root = tmp.path().join("media");
    std::fs::create_dir_all(&data_dir).unwrap();
    std::fs::create_dir_all(&root).unwrap();

    let src_a = root.join("a.mkv");
    let existing_b = root.join("b.mkv");
    std::fs::write(&src_a, "FILE_A").unwrap();
    std::fs::write(&existing_b, "FILE_B").unwrap();

    let db = Database::open(&data_dir.join("rollback.db")).unwrap();
    let mut cfg = db.load_config().unwrap();
    cfg.file_manager_roots.push(FileManagerRoot {
        id: "r-media".into(),
        name: "Media".into(),
        path: root.to_string_lossy().to_string(),
    });
    db.save_config(&cfg).await.unwrap();
    let gdrive = crate::gdrive::GoogleDriveHub::new("", 4.0).unwrap();
    let dispatcher = crate::integrations::IntegrationDispatcher::new().unwrap();
    let coord = SyncCoordinator::new(db, gdrive, dispatcher);

    // Phase 1 renames a.mkv -> .__sf_tmp_*, phase 2 collides with existing b.mkv and must roll back
    let res = execute_batch_rename(
        &coord,
        &FmBatchRenameExecuteReq {
            medium: "local".into(),
            drive_id: String::new(),
            items: vec![FmBatchRenamePreviewRow {
                id: src_a.to_string_lossy().to_string(),
                old_name: "a.mkv".into(),
                new_name: "b.mkv".into(),
                changed: true,
                conflict: None,
            }],
        },
    )
    .await
    .unwrap();

    assert_eq!(res.succeeded, 0);
    assert_eq!(res.failed, 1);
    assert!(
        src_a.exists(),
        "a.mkv must be rolled back to its original path"
    );
    assert_eq!(std::fs::read_to_string(&src_a).unwrap(), "FILE_A");
    assert_eq!(std::fs::read_to_string(&existing_b).unwrap(), "FILE_B");

    let leftover_tmps: Vec<String> = std::fs::read_dir(&root)
        .unwrap()
        .flatten()
        .map(|e| e.file_name().to_string_lossy().to_string())
        .filter(|n| n.starts_with(".__sf_tmp_"))
        .collect();
    assert!(
        leftover_tmps.is_empty(),
        "no .__sf_tmp_* temp files may remain after rollback, found: {:?}",
        leftover_tmps
    );
}

#[tokio::test]
async fn test_cached_episode_regex_case_insensitive_literal_and_async_preview() {
    let tmp = tempfile::tempdir().unwrap();
    let data_dir = tmp.path().join("data");
    let root = tmp.path().join("media");
    std::fs::create_dir_all(&data_dir).unwrap();
    std::fs::create_dir_all(&root).unwrap();

    let ep_sxe = root.join("Show.Name.S02E09.1080p.mkv");
    let ep_zh = root.join("测试番剧 第03集 [HEVC].mkv");
    let ep_lit = root.join("My.SHOW.Title.mkv");
    std::fs::write(&ep_sxe, "a").unwrap();
    std::fs::write(&ep_zh, "b").unwrap();
    std::fs::write(&ep_lit, "c").unwrap();

    let db = Database::open(&data_dir.join("preview.db")).unwrap();
    let mut cfg = db.load_config().unwrap();
    cfg.file_manager_roots.push(FileManagerRoot {
        id: "r-preview".into(),
        name: "Media".into(),
        path: root.to_string_lossy().to_string(),
    });
    db.save_config(&cfg).await.unwrap();
    let gdrive = crate::gdrive::GoogleDriveHub::new("", 4.0).unwrap();
    let dispatcher = crate::integrations::IntegrationDispatcher::new().unwrap();
    let coord = SyncCoordinator::new(db, gdrive, dispatcher);

    let items = vec![
        FmBatchRenameItemInput {
            id: ep_sxe.to_string_lossy().to_string(),
            name: "Show.Name.S02E09.1080p.mkv".into(),
            is_dir: false,
            parent_id: root.to_string_lossy().to_string(),
        },
        FmBatchRenameItemInput {
            id: ep_zh.to_string_lossy().to_string(),
            name: "测试番剧 第03集 [HEVC].mkv".into(),
            is_dir: false,
            parent_id: root.to_string_lossy().to_string(),
        },
    ];

    let ep_rule = FmBatchRenameRule {
        mode: "episode".into(),
        find: String::new(),
        replace: String::new(),
        use_regex: false,
        case_sensitive: false,
        include_ext: false,
        prefix: String::new(),
        suffix: String::new(),
        trim_start: 0,
        trim_end: 0,
        title: String::new(),
        season: None,
        ep_offset: 0,
        ep_pad: 2,
        keep_tags: false,
        start_num: 1,
        step: 1,
        template: "{title} S{season}E{ep}{ext}".into(),
        template_tokens: Vec::new(),
        field_overrides: Default::default(),
    };
    let ep_rows = preview_batch_rename(
        &coord,
        &FmBatchRenamePreviewReq {
            medium: "local".into(),
            drive_id: String::new(),
            items,
            rule: ep_rule.clone(),
        },
    )
    .await
    .unwrap();
    assert_eq!(ep_rows[0].new_name, "Show.Name S02E09.mkv");
    assert_eq!(ep_rows[1].new_name, "测试番剧 S01E03.mkv");

    // Case-insensitive literal replacement with regex metacharacters in `find`.
    let lit_rule = FmBatchRenameRule {
        mode: "replace".into(),
        find: ".show.".into(),
        replace: "_Series_".into(),
        use_regex: false,
        case_sensitive: false,
        ..ep_rule
    };
    let lit_rows = preview_batch_rename(
        &coord,
        &FmBatchRenamePreviewReq {
            medium: "local".into(),
            drive_id: String::new(),
            items: vec![FmBatchRenameItemInput {
                id: ep_lit.to_string_lossy().to_string(),
                name: "My.SHOW.Title.mkv".into(),
                is_dir: false,
                parent_id: root.to_string_lossy().to_string(),
            }],
            rule: lit_rule.clone(),
        },
    )
    .await
    .unwrap();
    assert_eq!(lit_rows[0].new_name, "My_Series_Title.mkv");
    assert!(lit_rows[0].changed);
    assert!(lit_rows[0].conflict.is_none());

    // Local preview enforces the 212-byte UTF-8 ceiling for two-phase temp renames
    let long_rule = FmBatchRenameRule {
        mode: "replace".into(),
        find: "My.SHOW.Title".into(),
        replace: format!("{}ab", "测".repeat(69)),
        use_regex: false,
        case_sensitive: true,
        ..lit_rule
    };
    let long_rows = preview_batch_rename(
        &coord,
        &FmBatchRenamePreviewReq {
            medium: "local".into(),
            drive_id: String::new(),
            items: vec![FmBatchRenameItemInput {
                id: ep_lit.to_string_lossy().to_string(),
                name: "My.SHOW.Title.mkv".into(),
                is_dir: false,
                parent_id: root.to_string_lossy().to_string(),
            }],
            rule: long_rule,
        },
    )
    .await
    .unwrap();
    assert_eq!(long_rows[0].new_name.len(), 213);
    assert!(long_rows[0]
        .conflict
        .as_deref()
        .is_some_and(|c| c.contains("212")));
}

#[derive(Clone, Copy)]
enum RenameFaultKind {
    Forbidden403,
    RateLimit429,
    AuthDead401,
}

fn rename_fault_response(
    kind: RenameFaultKind,
) -> (axum::http::StatusCode, axum::Json<serde_json::Value>) {
    match kind {
        RenameFaultKind::Forbidden403 => (
            axum::http::StatusCode::FORBIDDEN,
            axum::Json(serde_json::json!({
                "error": { "code": 403, "message": "insufficientFilePermissions" }
            })),
        ),
        RenameFaultKind::RateLimit429 => (
            axum::http::StatusCode::TOO_MANY_REQUESTS,
            axum::Json(serde_json::json!({
                "error": { "code": 429, "message": "rateLimitExceeded" }
            })),
        ),
        RenameFaultKind::AuthDead401 => (
            axum::http::StatusCode::UNAUTHORIZED,
            axum::Json(serde_json::json!({
                "error": { "code": 401, "message": "Invalid Credentials" }
            })),
        ),
    }
}

async fn setup_rename_failover_env(
    db: &Database,
    drive_id: &str,
    base_url: &str,
) -> (SyncCoordinator, GoogleAccount, GoogleAccount) {
    let make_acc = |id: &str, read_only: bool| GoogleAccount {
        id: id.into(),
        name: id.into(),
        email: format!("{}@example.com", id),
        auth_type: GoogleAuthType::OAuth,
        client_id: "cid".into(),
        client_secret: "csec".into(),
        refresh_token: "rt".into(),
        sa_private_key: String::new(),
        sa_project_id: String::new(),
        sa_token_uri: String::new(),
        oauth_scopes: String::new(),
        qps_limit: Some(500.0),
        enabled: true,
        read_only_lock: read_only,
        created_at: chrono::Utc::now(),
    };
    let acc_primary = make_acc("acc_primary", true);
    let acc_w1 = make_acc("acc_w1", false);
    let acc_w2 = make_acc("acc_w2", false);
    db.upsert_account(&acc_primary).await.unwrap();
    db.upsert_account(&acc_w1).await.unwrap();
    db.upsert_account(&acc_w2).await.unwrap();

    let pool = AccountPool {
        id: format!("pool_{}", drive_id),
        name: "RenamePool".into(),
        description: String::new(),
        account_ids: vec![acc_w1.id.clone(), acc_w2.id.clone()],
        strategy: PoolScheduleStrategy::Failover,
        max_concurrency: 4,
        cooldown_base_secs: 5,
        created_at: chrono::Utc::now(),
    };
    db.upsert_pool(&pool).await.unwrap();

    let drive = DriveRecord {
        drive_id: drive_id.into(),
        drive_name: "RenameDrive".into(),
        account_id: acc_primary.id.clone(),
        watch_account_id: String::new(),
        pool_id: pool.id.clone(),
        pull_concurrency_mode: "auto".into(),
        pull_concurrency: 0,
        pull_stream_cap: 0,
        pull_calibrated_at: None,
        remark: String::new(),
        is_team_drive: true,
        start_page_token: String::new(),
        watch_channel_id: String::new(),
        watch_resource_id: String::new(),
        watch_expiration: None,
        last_full_sync_at: None,
        last_inc_sync_at: None,
        total_nodes: 0,
        provider_type: Default::default(),
        provider_config_json: "{}".to_string(),
    };
    db.upsert_drive(&drive).await.unwrap();

    let gdrive =
        crate::gdrive::GoogleDriveHub::new_with_base_urls("", 500.0, base_url, base_url).unwrap();
    gdrive.set_retry_backoff_ms(0);
    gdrive.seed_test_access_token(&acc_w1.id, "tok_w1");
    gdrive.seed_test_access_token(&acc_w2.id, "tok_w2");
    let dispatcher = crate::integrations::IntegrationDispatcher::new().unwrap();
    (
        SyncCoordinator::new(db.clone(), gdrive, dispatcher),
        acc_w1,
        acc_w2,
    )
}

fn assert_rename_fault_health(
    coord: &SyncCoordinator,
    acc_w1: &GoogleAccount,
    acc_w2: &GoogleAccount,
    fault: RenameFaultKind,
) {
    let snaps = coord
        .gdrive
        .pool()
        .get_account_health_snapshots(&[acc_w1.clone(), acc_w2.clone()]);
    let s1 = snaps.iter().find(|s| s.account_id == acc_w1.id).unwrap();
    let s2 = snaps.iter().find(|s| s.account_id == acc_w2.id).unwrap();
    assert!(s1.total_errors >= 1);
    assert!(s2.total_requests >= 1);
    assert_eq!(s2.total_errors, 0);
    match fault {
        RenameFaultKind::Forbidden403 => assert!(s1.consecutive_failures >= 1),
        RenameFaultKind::RateLimit429 => {
            assert_eq!(s1.status, "cooling");
            assert!(s1.cooldown_remaining_secs > 0);
        }
        RenameFaultKind::AuthDead401 => {
            assert_eq!(s1.status, "dead");
            assert!(s1.dead_reason.is_some());
        }
    }
}

async fn start_rename_mock_server(
    fault: RenameFaultKind,
) -> (
    String,
    tokio::task::JoinHandle<()>,
    std::sync::Arc<std::sync::atomic::AtomicUsize>,
    std::sync::Arc<std::sync::atomic::AtomicUsize>,
) {
    use axum::{
        extract::Path as AxumPath,
        http::HeaderMap,
        routing::{patch, post},
        Json, Router,
    };
    use std::sync::atomic::{AtomicUsize, Ordering};
    use std::sync::Arc;

    let w1_hits = Arc::new(AtomicUsize::new(0));
    let w2_hits = Arc::new(AtomicUsize::new(0));
    let app = Router::new()
        .route(
            "/token",
            post(|| async {
                (
                    axum::http::StatusCode::BAD_REQUEST,
                    Json(serde_json::json!({ "error": "invalid_grant" })),
                )
            }),
        )
        .route(
            "/drive/v3/files/:id",
            patch({
                let w1_hits = w1_hits.clone();
                let w2_hits = w2_hits.clone();
                move |AxumPath(id): AxumPath<String>,
                      headers: HeaderMap,
                      Json(body): Json<serde_json::Value>| {
                    let w1_hits = w1_hits.clone();
                    let w2_hits = w2_hits.clone();
                    async move {
                        let auth = headers
                            .get(axum::http::header::AUTHORIZATION)
                            .and_then(|v| v.to_str().ok())
                            .unwrap_or("");
                        if auth == "Bearer tok_w1" {
                            w1_hits.fetch_add(1, Ordering::SeqCst);
                            return rename_fault_response(fault);
                        }
                        w2_hits.fetch_add(1, Ordering::SeqCst);
                        let name = body
                            .get("name")
                            .and_then(|v| v.as_str())
                            .unwrap_or("renamed");
                        (
                            axum::http::StatusCode::OK,
                            Json(serde_json::json!({ "id": id, "name": name })),
                        )
                    }
                }
            }),
        );
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    let srv = tokio::spawn(async move {
        let _ = axum::serve(listener, app).await;
    });
    (format!("http://{}", addr), srv, w1_hits, w2_hits)
}

async fn run_rename_single_fault_case(fault: RenameFaultKind) {
    use std::sync::atomic::Ordering;

    let tmp = tempfile::tempdir().unwrap();
    let db = Database::open(&tmp.path().join("rename_fault.db")).unwrap();
    let (base_url, srv, w1_hits, w2_hits) = start_rename_mock_server(fault).await;
    let (coord, acc_w1, acc_w2) = setup_rename_failover_env(&db, "drv_rn", &base_url).await;
    let drive = db.get_drive("drv_rn").await.unwrap().unwrap();
    db.replace_drive_tree(
        &drive,
        &[CloudNode {
            id: "rn_1".into(),
            drive_id: "drv_rn".into(),
            parent_id: "drv_rn".into(),
            name: "old.mkv".into(),
            mime_type: "video/x-matroska".into(),
            is_dir: false,
            size: 100,
            md5_checksum: String::new(),
            modified_time: 1,
            shortcut_target_id: String::new(),
            shortcut_target_mime: String::new(),
            trashed: false,
        }],
    )
    .await
    .unwrap();

    rename_item(
        &coord,
        &FmRenameReq {
            medium: "gdrive".into(),
            drive_id: "drv_rn".into(),
            item_id: "rn_1".into(),
            new_name: "new.mkv".into(),
        },
    )
    .await
    .unwrap();

    let node = db.get_node("rn_1").await.unwrap().unwrap();
    assert_eq!(node.name, "new.mkv");
    let w1_after_first = w1_hits.load(Ordering::SeqCst);
    assert!(w1_after_first >= 1);
    assert_eq!(w2_hits.load(Ordering::SeqCst), 1);
    assert_rename_fault_health(&coord, &acc_w1, &acc_w2, fault);

    rename_item(
        &coord,
        &FmRenameReq {
            medium: "gdrive".into(),
            drive_id: "drv_rn".into(),
            item_id: "rn_1".into(),
            new_name: "final.mkv".into(),
        },
    )
    .await
    .unwrap();
    srv.abort();

    assert_eq!(
        db.get_node("rn_1").await.unwrap().unwrap().name,
        "final.mkv"
    );
    assert_eq!(w1_hits.load(Ordering::SeqCst), w1_after_first);
    assert_eq!(w2_hits.load(Ordering::SeqCst), 2);
}

#[tokio::test]
async fn test_rename_cloud_item_pooled_failover_on_403_429_401() {
    run_rename_single_fault_case(RenameFaultKind::Forbidden403).await;
    run_rename_single_fault_case(RenameFaultKind::RateLimit429).await;
    run_rename_single_fault_case(RenameFaultKind::AuthDead401).await;
}

async fn run_batch_rename_fault_case(fault: RenameFaultKind) {
    use std::sync::atomic::Ordering;

    let tmp = tempfile::tempdir().unwrap();
    let db = Database::open(&tmp.path().join("batch_rename_fault.db")).unwrap();
    let (base_url, srv, w1_hits, w2_hits) = start_rename_mock_server(fault).await;
    let (coord, acc_w1, acc_w2) = setup_rename_failover_env(&db, "drv_brn", &base_url).await;
    let drive = db.get_drive("drv_brn").await.unwrap().unwrap();
    let make_file = |id: &str, name: &str| CloudNode {
        id: id.into(),
        drive_id: "drv_brn".into(),
        parent_id: "drv_brn".into(),
        name: name.into(),
        mime_type: "video/x-matroska".into(),
        is_dir: false,
        size: 100,
        md5_checksum: String::new(),
        modified_time: 1,
        shortcut_target_id: String::new(),
        shortcut_target_mime: String::new(),
        trashed: false,
    };
    db.replace_drive_tree(
        &drive,
        &[make_file("br_1", "ep1.mkv"), make_file("br_2", "ep2.mkv")],
    )
    .await
    .unwrap();

    let res = execute_batch_rename(
        &coord,
        &FmBatchRenameExecuteReq {
            medium: "gdrive".into(),
            drive_id: "drv_brn".into(),
            items: vec![
                FmBatchRenamePreviewRow {
                    id: "br_1".into(),
                    old_name: "ep1.mkv".into(),
                    new_name: "S01E01.mkv".into(),
                    changed: true,
                    conflict: None,
                },
                FmBatchRenamePreviewRow {
                    id: "br_2".into(),
                    old_name: "ep2.mkv".into(),
                    new_name: "S01E02.mkv".into(),
                    changed: true,
                    conflict: None,
                },
            ],
        },
    )
    .await
    .unwrap();
    srv.abort();

    assert_eq!(res.succeeded, 2);
    assert_eq!(res.failed, 0);
    assert!(res.errors.is_empty());
    assert_eq!(
        db.get_node("br_1").await.unwrap().unwrap().name,
        "S01E01.mkv"
    );
    assert_eq!(
        db.get_node("br_2").await.unwrap().unwrap().name,
        "S01E02.mkv"
    );
    assert!(w1_hits.load(Ordering::SeqCst) >= 1);
    assert_eq!(w2_hits.load(Ordering::SeqCst), 2);
    assert_rename_fault_health(&coord, &acc_w1, &acc_w2, fault);
}

#[tokio::test]
async fn test_execute_cloud_batch_rename_pooled_failover_on_403_429_401() {
    run_batch_rename_fault_case(RenameFaultKind::Forbidden403).await;
    run_batch_rename_fault_case(RenameFaultKind::RateLimit429).await;
    run_batch_rename_fault_case(RenameFaultKind::AuthDead401).await;
}

#[tokio::test]
async fn test_local_rename_rejects_invalid_names_and_batch_duplicates_upfront() {
    let tmp = tempfile::tempdir().unwrap();
    let data_dir = tmp.path().join("data");
    let root = tmp.path().join("media");
    std::fs::create_dir_all(&data_dir).unwrap();
    std::fs::create_dir_all(&root).unwrap();

    let file_a = root.join("a.mkv");
    let file_b = root.join("b.mkv");
    std::fs::write(&file_a, b"A").unwrap();
    std::fs::write(&file_b, b"B").unwrap();

    let db = Database::open(&data_dir.join("rename_edge.db")).unwrap();
    let mut cfg = db.load_config().unwrap();
    cfg.file_manager_roots.push(FileManagerRoot {
        id: "r-media".into(),
        name: "Media".into(),
        path: root.to_string_lossy().to_string(),
    });
    db.save_config(&cfg).await.unwrap();
    let gdrive = crate::gdrive::GoogleDriveHub::new("", 4.0).unwrap();
    let dispatcher = crate::integrations::IntegrationDispatcher::new().unwrap();
    let coord = SyncCoordinator::new(db, gdrive, dispatcher);

    // Invalid, empty, dot, traversal, and NUL filenames must be rejected upfront.
    for bad_name in ["", "   ", ".", "..", "sub/a.mkv", "sub\\a.mkv", "bad\0name"] {
        let err = rename_item(
            &coord,
            &FmRenameReq {
                medium: "local".into(),
                drive_id: String::new(),
                item_id: file_a.to_string_lossy().to_string(),
                new_name: bad_name.into(),
            },
        )
        .await
        .unwrap_err();
        assert!(
            err.to_string().contains("不合法"),
            "expected invalid filename error for {:?}, got: {}",
            bad_name,
            err
        );
    }
    assert!(file_a.exists());

    // Duplicate source paths in a batch must fail upfront without mutating disk.
    let dup_src_err = execute_batch_rename(
        &coord,
        &FmBatchRenameExecuteReq {
            medium: "local".into(),
            drive_id: String::new(),
            items: vec![
                FmBatchRenamePreviewRow {
                    id: file_a.to_string_lossy().to_string(),
                    old_name: "a.mkv".into(),
                    new_name: "a1.mkv".into(),
                    changed: true,
                    conflict: None,
                },
                FmBatchRenamePreviewRow {
                    id: format!("  {}  ", file_a.to_string_lossy()),
                    old_name: "a.mkv".into(),
                    new_name: "a2.mkv".into(),
                    changed: true,
                    conflict: None,
                },
            ],
        },
    )
    .await
    .unwrap_err();
    assert!(dup_src_err.to_string().contains("重复源路径"));
    assert!(file_a.exists());
    assert!(!root.join("a1.mkv").exists());

    // Duplicate target names in a batch must fail upfront without mutating disk.
    let dup_dst_err = execute_batch_rename(
        &coord,
        &FmBatchRenameExecuteReq {
            medium: "local".into(),
            drive_id: String::new(),
            items: vec![
                FmBatchRenamePreviewRow {
                    id: file_a.to_string_lossy().to_string(),
                    old_name: "a.mkv".into(),
                    new_name: "same.mkv".into(),
                    changed: true,
                    conflict: None,
                },
                FmBatchRenamePreviewRow {
                    id: file_b.to_string_lossy().to_string(),
                    old_name: "b.mkv".into(),
                    new_name: "same.mkv".into(),
                    changed: true,
                    conflict: None,
                },
            ],
        },
    )
    .await
    .unwrap_err();
    assert!(dup_dst_err.to_string().contains("重复目标名称"));
    assert!(file_a.exists());
    assert!(file_b.exists());
    assert!(!root.join("same.mkv").exists());

    // Cyclic swap with surrounding whitespace on item IDs succeeds cleanly.
    let swap_res = execute_batch_rename(
        &coord,
        &FmBatchRenameExecuteReq {
            medium: "local".into(),
            drive_id: String::new(),
            items: vec![
                FmBatchRenamePreviewRow {
                    id: format!(" {} ", file_a.to_string_lossy()),
                    old_name: "a.mkv".into(),
                    new_name: "b.mkv".into(),
                    changed: true,
                    conflict: None,
                },
                FmBatchRenamePreviewRow {
                    id: format!(" {} ", file_b.to_string_lossy()),
                    old_name: "b.mkv".into(),
                    new_name: "a.mkv".into(),
                    changed: true,
                    conflict: None,
                },
            ],
        },
    )
    .await
    .unwrap();
    assert_eq!(swap_res.succeeded, 2);
    assert_eq!(swap_res.failed, 0);
    assert_eq!(std::fs::read(&file_a).unwrap(), b"B");
    assert_eq!(std::fs::read(&file_b).unwrap(), b"A");

    coord.shutdown_log_writer().await;
}
