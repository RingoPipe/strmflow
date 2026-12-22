use super::super::blocking::{run_blocking_fs, BlockingFsTier};
use super::super::security::{
    collect_allowed_local_roots, resolve_allowed_existing_mutation_path_with_roots,
};
use super::super::types::{FmOpResult, FmTransferReq};
use super::super::{
    notify_rclone_paths, resolve_cloud_folder_in_drive, resolve_drive_writable_pool_or_err,
    CloudWritePool,
};
use crate::engine::{ReconcileOutcome, SyncCoordinator};
use crate::integrations::RcloneRefreshHint;
use crate::models::{CloudNode, GoogleAccount, PoolScheduleStrategy};
use anyhow::{anyhow, Result};
use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::Arc;
use tokio::sync::Semaphore;

struct LocalUploadTarget {
    accts: Vec<GoogleAccount>,
    pkey: String,
    strat: PoolScheduleStrategy,
    cd: u64,
    dst_drive_id: String,
    dst_fid: String,
}

struct LocalUploadJob {
    read_path: PathBuf,
    unlink_path: PathBuf,
    fname: String,
}

async fn upload_one_local_file(
    coord: SyncCoordinator,
    target: Arc<LocalUploadTarget>,
    job: LocalUploadJob,
) -> std::result::Result<(PathBuf, String, CloudNode), String> {
    let uploaded = coord
        .gdrive
        .pool()
        .upload_file_resumable_pooled(
            crate::gdrive::PoolCallCtx {
                candidates: &target.accts,
                pool_key: &target.pkey,
                strategy: target.strat,
                cooldown_base_secs: target.cd,
            },
            crate::gdrive::UploadFileRequest {
                drive_id: &target.dst_drive_id,
                parent_id: &target.dst_fid,
                existing_file_id: None,
                file_name: &job.fname,
            },
            &job.read_path,
        )
        .await
        .map_err(|e| format!("上传 '{}' 失败: {}", job.fname, e))?;

    Ok((job.unlink_path, job.fname, uploaded))
}

async fn plan_local_upload_jobs(
    coord: &SyncCoordinator,
    item_ids: &[String],
) -> Result<(Vec<LocalUploadJob>, usize, Vec<String>)> {
    let allowed_roots = collect_allowed_local_roots(coord).await?;
    let coord_plan = coord.clone();
    let item_ids = item_ids.to_vec();
    run_blocking_fs(
        coord,
        BlockingFsTier::Interactive,
        "上传路径校验",
        move || -> Result<_> {
            let mut upload_jobs: Vec<LocalUploadJob> = Vec::new();
            let mut plan_failed = 0usize;
            let mut plan_errors: Vec<String> = Vec::new();
            for raw in &item_ids {
                let resolved = resolve_allowed_existing_mutation_path_with_roots(
                    &coord_plan,
                    raw.trim(),
                    &allowed_roots,
                )?;
                if resolved.target_path.is_dir() {
                    plan_failed += 1;
                    plan_errors.push(format!(
                        "暂仅支持上传单个或多个文件（跳过目录 '{}'）",
                        resolved.entry_path.display()
                    ));
                    continue;
                }
                let fname = resolved
                    .entry_path
                    .file_name()
                    .map(|n| n.to_string_lossy().to_string())
                    .unwrap_or_else(|| "file".into());
                upload_jobs.push(LocalUploadJob {
                    read_path: resolved.target_path,
                    unlink_path: resolved.entry_path,
                    fname,
                });
            }
            Ok((upload_jobs, plan_failed, plan_errors))
        },
    )
    .await
}

async fn reconcile_uploaded_items(
    coord: &SyncCoordinator,
    dst_drive_id: &str,
    uploaded_items: &[(PathBuf, String, CloudNode)],
    hints: &mut Vec<RcloneRefreshHint>,
    out: &mut FmOpResult,
) -> bool {
    match coord
        .reconcile_drive_after_cloud_mutation(
            dst_drive_id,
            "FileManagerUpload",
            uploaded_items.len(),
        )
        .await
    {
        Ok(
            ReconcileOutcome::Committed
            | ReconcileOutcome::Deferred
            | ReconcileOutcome::FallbackRequired,
        ) => true,
        Ok(ReconcileOutcome::Untokenized) => {
            let nodes_to_commit: Vec<CloudNode> =
                uploaded_items.iter().map(|(_, _, n)| n.clone()).collect();
            let dst_drive_id_w = dst_drive_id.to_string();
            let db_res: Result<HashMap<String, Option<String>>> = {
                let drive_lock = coord.lock_for_drive(dst_drive_id);
                let _guard = drive_lock.lock().await;
                coord
                    .db
                    .run_blocking_write(move |db| {
                        db.upsert_nodes_batch(&nodes_to_commit)?;
                        db.refresh_drive_node_count(&dst_drive_id_w)?;
                        let id_refs: Vec<&str> =
                            nodes_to_commit.iter().map(|n| n.id.as_str()).collect();
                        let snapshots = db.get_nodes_with_paths_batch(&id_refs)?;
                        Ok(snapshots
                            .into_iter()
                            .map(|(id, (_, path))| (id, path))
                            .collect())
                    })
                    .await
            };
            match db_res {
                Ok(mut resolved_paths) => {
                    for (_, _, uploaded) in uploaded_items {
                        if let Some(p) = resolved_paths.remove(&uploaded.id).flatten() {
                            hints.push(RcloneRefreshHint {
                                path: p,
                                is_dir: false,
                                is_deleted: false,
                            });
                        }
                    }
                    true
                }
                Err(e) => {
                    out.errors.push(format!("更新本地目录树失败: {}", e));
                    false
                }
            }
        }
        Err(e) => {
            out.errors.push(format!("上传后同步追平失败: {}", e));
            false
        }
    }
}

async fn execute_local_upload_jobs(
    coord: &SyncCoordinator,
    pool: CloudWritePool,
    dst_fid: &str,
    is_move: bool,
    upload_jobs: Vec<LocalUploadJob>,
    out: &mut FmOpResult,
) -> Result<Vec<RcloneRefreshHint>> {
    let mut hints = Vec::new();
    if upload_jobs.is_empty() {
        return Ok(hints);
    }
    let dst_drive_id = pool.drive_id;
    let eff_streams = crate::gdrive::auto_cloud_write_streams(pool.accts.len(), 0)
        .min(upload_jobs.len())
        .max(1);
    let sem = Arc::new(Semaphore::new(eff_streams));
    let target = Arc::new(LocalUploadTarget {
        accts: pool.accts,
        pkey: pool.pool_key,
        strat: pool.strategy,
        cd: pool.cooldown_secs,
        dst_drive_id: dst_drive_id.clone(),
        dst_fid: dst_fid.to_string(),
    });
    let mut handles = Vec::with_capacity(upload_jobs.len());
    for job in upload_jobs {
        let permit = sem.clone().acquire_owned().await?;
        let coord_c = coord.clone();
        let target_c = Arc::clone(&target);
        handles.push(tokio::spawn(async move {
            let _permit = permit;
            upload_one_local_file(coord_c, target_c, job).await
        }));
    }
    let mut uploaded_items: Vec<(PathBuf, String, CloudNode)> = Vec::new();
    for h in handles {
        match h.await {
            Ok(Ok(item)) => uploaded_items.push(item),
            Ok(Err(e)) => {
                out.failed += 1;
                out.errors.push(e);
            }
            Err(e) => {
                out.failed += 1;
                out.errors.push(format!("上传任务异常: {}", e));
            }
        }
    }
    if uploaded_items.is_empty() {
        return Ok(hints);
    }

    let sqlite_committed =
        reconcile_uploaded_items(coord, &dst_drive_id, &uploaded_items, &mut hints, out).await;
    if !sqlite_committed {
        out.failed += uploaded_items.len();
        return Ok(hints);
    }

    for (src, fname, _) in &uploaded_items {
        if is_move {
            if let Err(e) = tokio::fs::remove_file(src).await {
                out.failed += 1;
                out.errors.push(format!(
                    "已上传 '{}'，但删除本地源文件 '{}' 失败: {}",
                    fname,
                    src.display(),
                    e
                ));
                continue;
            }
        }
        out.succeeded += 1;
        out.messages.push(format!("已上传 {}", fname));
    }

    Ok(hints)
}

pub(super) async fn transfer_local_to_cloud(
    coord: &SyncCoordinator,
    req: &FmTransferReq,
    is_move: bool,
    mut out: FmOpResult,
) -> Result<FmOpResult> {
    let dst_drive_id_q = req.dst_drive_id.trim().to_string();
    let dst_folder_id_q = req.dst_folder_id.clone();
    let (dst_drive, dst_acc, dst_fid) = coord
        .db
        .run_blocking(move |db| {
            let dst_drive = db
                .get_drive(&dst_drive_id_q)?
                .ok_or_else(|| anyhow!("目标网盘不存在"))?;
            let dst_acc = db
                .get_account(&dst_drive.account_id)?
                .ok_or_else(|| anyhow!("未找到目标网盘账号"))?;
            let dst_fid =
                resolve_cloud_folder_in_drive(&db, &dst_folder_id_q, &dst_drive.drive_id)?;
            Ok((dst_drive, dst_acc, dst_fid))
        })
        .await?;
    let pool =
        resolve_drive_writable_pool_or_err(coord, &dst_drive, &dst_acc, false, "上传文件").await?;

    let (upload_jobs, plan_failed, plan_errors) =
        plan_local_upload_jobs(coord, &req.item_ids).await?;
    out.failed += plan_failed;
    out.errors.extend(plan_errors);

    let hints =
        execute_local_upload_jobs(coord, pool, &dst_fid, is_move, upload_jobs, &mut out).await?;

    notify_rclone_paths(coord, hints).await;
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::db::Database;
    use crate::gdrive::GoogleDriveHub;
    use crate::integrations::IntegrationDispatcher;
    use crate::models::{DriveRecord, GoogleAuthType, RcloneTarget};
    use axum::{
        http::StatusCode,
        response::IntoResponse,
        routing::{get, post, put},
        Json, Router,
    };
    use chrono::Utc;
    use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};

    fn build_upload_mock_router(
        db: Database,
        fail_changes: Arc<AtomicBool>,
        rclone_hits: Arc<AtomicUsize>,
    ) -> Router {
        let upload_seq = Arc::new(AtomicUsize::new(0));
        let upload_seq_c = Arc::clone(&upload_seq);
        let cas_seq = Arc::new(AtomicUsize::new(0));
        Router::new()
            .route(
                "/upload/drive/v3/files",
                post(move || {
                    let seq = upload_seq_c.fetch_add(1, Ordering::SeqCst) + 1;
                    async move {
                        let loc = format!("/upload_session/{}", seq);
                        (
                            StatusCode::OK,
                            [(axum::http::header::LOCATION, loc)],
                            String::new(),
                        )
                    }
                }),
            )
            .route(
                "/upload_session/:seq",
                put(
                    |axum::extract::Path(seq): axum::extract::Path<usize>| async move {
                        Json(serde_json::json!({
                            "id": format!("up_node_{}", seq),
                            "name": format!("file_{}.srt", seq),
                            "mimeType": "text/plain",
                            "parents": ["fld_dst"],
                            "size": "5",
                            "md5Checksum": "md5_up",
                            "modifiedTime": "2026-01-01T00:00:00Z",
                            "trashed": false
                        }))
                    },
                ),
            )
            .route(
                "/drive/v3/changes",
                get(move || {
                    let fail = Arc::clone(&fail_changes);
                    let cas_seq = Arc::clone(&cas_seq);
                    let db = db.clone();
                    async move {
                        if fail.load(Ordering::SeqCst) {
                            return (
                                StatusCode::BAD_REQUEST,
                                Json(serde_json::json!({ "error": "injected changes failure" })),
                            )
                                .into_response();
                        }
                        let seq = cas_seq.fetch_add(1, Ordering::SeqCst) + 1;
                        let bumped = format!("tok_up_race_{}", seq);
                        let _ = db.refresh_drive_stats_and_token("drv_up", &bumped).await;
                        Json(serde_json::json!({
                            "newStartPageToken": format!("tok_up_next_{}", seq),
                            "changes": [{
                                "fileId": "f_cas",
                                "removed": false,
                                "file": {
                                    "id": "f_cas",
                                    "name": "Cas.mkv",
                                    "mimeType": "video/x-matroska",
                                    "parents": ["drv_up"],
                                    "size": "1024",
                                    "md5Checksum": "md5_cas",
                                    "modifiedTime": "2026-01-01T00:00:00Z",
                                    "trashed": false
                                }
                            }]
                        }))
                        .into_response()
                    }
                }),
            )
            .route(
                "/vfs/refresh",
                post(move || {
                    let hits = Arc::clone(&rclone_hits);
                    async move {
                        hits.fetch_add(1, Ordering::SeqCst);
                        Json(serde_json::json!({ "result": {} }))
                    }
                }),
            )
    }

    async fn setup_upload_fixture(
        fail_changes: Arc<AtomicBool>,
        rclone_hits: Arc<AtomicUsize>,
    ) -> (
        tempfile::TempDir,
        tempfile::TempDir,
        PathBuf,
        SyncCoordinator,
        tokio::task::JoinHandle<()>,
    ) {
        let tmp_dir = tempfile::TempDir::new().unwrap();
        let media_tmp = tempfile::TempDir::new().unwrap();
        let media_root = media_tmp.path().join("media");
        std::fs::create_dir_all(&media_root).unwrap();
        let db = Database::open(&tmp_dir.path().join("bridge_upload.db")).unwrap();

        let app = build_upload_mock_router(db.clone(), fail_changes, rclone_hits);

        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let base_url = format!("http://{}", listener.local_addr().unwrap());
        let srv = tokio::spawn(async move {
            let _ = axum::serve(listener, app).await;
        });

        let acc = GoogleAccount {
            id: "acc_up".into(),
            name: "UploadAcc".into(),
            email: "up@example.com".into(),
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
        };
        db.upsert_account(&acc).await.unwrap();
        db.upsert_drive(&DriveRecord {
            drive_id: "drv_up".into(),
            account_id: acc.id.clone(),
            watch_account_id: String::new(),
            pool_id: String::new(),
            pull_concurrency_mode: "auto".into(),
            pull_concurrency: 0,
            pull_stream_cap: 0,
            pull_calibrated_at: None,
            drive_name: "UploadDrive".into(),
            remark: String::new(),
            is_team_drive: true,
            start_page_token: "tok_1".into(),
            watch_channel_id: String::new(),
            watch_resource_id: String::new(),
            watch_expiration: None,
            total_nodes: 1,
            last_full_sync_at: None,
            last_inc_sync_at: None,
        })
        .await
        .unwrap();
        db.upsert_node(&CloudNode {
            id: "fld_dst".into(),
            drive_id: "drv_up".into(),
            parent_id: "drv_up".into(),
            name: "Dst".into(),
            mime_type: "application/vnd.google-apps.folder".into(),
            is_dir: true,
            size: 0,
            md5_checksum: String::new(),
            modified_time: 100,
            shortcut_target_id: String::new(),
            shortcut_target_mime: String::new(),
            trashed: false,
        })
        .await
        .unwrap();

        let mut cfg = db.load_config().unwrap();
        cfg.file_manager_roots.push(crate::models::FileManagerRoot {
            id: "root_media".into(),
            name: "Media".into(),
            path: media_root.to_string_lossy().to_string(),
        });
        cfg.rclone_targets.push(RcloneTarget {
            id: "rc_up".into(),
            name: "RC".into(),
            enabled: true,
            host: base_url.clone(),
            endpoint: "/vfs/refresh".into(),
            username: String::new(),
            password: String::new(),
            clear_password: false,
            timeout_seconds: 10,
            wait_sync: false,
            regex_mappings: vec![],
            mappings: vec![],
        });
        db.save_config(&cfg).await.unwrap();

        let gdrive = GoogleDriveHub::new_with_base_urls("", 1000.0, &base_url, &base_url).unwrap();
        gdrive.seed_test_access_token(&acc.id, "tok_up");
        let coord = SyncCoordinator::new(db, gdrive, IntegrationDispatcher::new().unwrap())
            .with_allowed_local_roots(vec![media_root.clone()]);

        (tmp_dir, media_tmp, media_root, coord, srv)
    }

    #[tokio::test]
    async fn test_bridge_upload_fallback_and_safe_post_commit_unlink() {
        let fail_changes = Arc::new(AtomicBool::new(false));
        let rclone_hits = Arc::new(AtomicUsize::new(0));
        let (_tmp, _media_tmp, media_root, coord, srv) =
            setup_upload_fixture(Arc::clone(&fail_changes), Arc::clone(&rclone_hits)).await;

        // Tokenized drive with CAS exhaustion preserves single-writer ownership (no gd_nodes write)
        // while unlinking local move source after reconciliation completes without hard error.
        let src_ok = media_root.join("ok.srt");
        std::fs::write(&src_ok, b"hello").unwrap();
        let req_ok = FmTransferReq {
            src_medium: "local".into(),
            src_drive_id: String::new(),
            item_ids: vec![src_ok.to_string_lossy().to_string()],
            dst_medium: "gdrive".into(),
            dst_drive_id: "drv_up".into(),
            dst_path: String::new(),
            dst_folder_id: "fld_dst".into(),
            delete_source: false,
        };
        let out_ok = transfer_local_to_cloud(
            &coord,
            &req_ok,
            true,
            FmOpResult {
                succeeded: 0,
                failed: 0,
                messages: Vec::new(),
                errors: Vec::new(),
            },
        )
        .await
        .unwrap();
        assert_eq!(out_ok.succeeded, 1, "errors: {:?}", out_ok.errors);
        assert_eq!(out_ok.failed, 0);
        assert!(!src_ok.exists());
        assert!(coord.db.get_node("up_node_1").await.unwrap().is_none());
        assert_eq!(rclone_hits.load(Ordering::SeqCst), 0);

        // Reconciliation error preserves local move source on disk and increments failed count.
        fail_changes.store(true, Ordering::SeqCst);
        let src_keep = media_root.join("keep_on_err.srt");
        std::fs::write(&src_keep, b"hello").unwrap();
        let req_err = FmTransferReq {
            item_ids: vec![src_keep.to_string_lossy().to_string()],
            ..req_ok.clone()
        };
        let out_err = transfer_local_to_cloud(
            &coord,
            &req_err,
            true,
            FmOpResult {
                succeeded: 0,
                failed: 0,
                messages: Vec::new(),
                errors: Vec::new(),
            },
        )
        .await
        .unwrap();
        assert_eq!(out_err.succeeded, 0);
        assert_eq!(out_err.failed, 1);
        assert!(!out_err.errors.is_empty());
        assert!(
            src_keep.exists(),
            "local move source must remain on disk when reconciliation fails"
        );

        // Untokenized drive runs locked SQLite fallback, emits Rclone hint, and unlinks source.
        fail_changes.store(false, Ordering::SeqCst);
        let mut drive = coord.db.get_drive("drv_up").await.unwrap().unwrap();
        drive.start_page_token = String::new();
        coord.db.upsert_drive(&drive).await.unwrap();
        let src_untok = media_root.join("untok.srt");
        std::fs::write(&src_untok, b"hello").unwrap();
        let req_untok = FmTransferReq {
            item_ids: vec![src_untok.to_string_lossy().to_string()],
            ..req_ok
        };
        let out_untok = transfer_local_to_cloud(
            &coord,
            &req_untok,
            true,
            FmOpResult {
                succeeded: 0,
                failed: 0,
                messages: Vec::new(),
                errors: Vec::new(),
            },
        )
        .await
        .unwrap();
        assert_eq!(out_untok.succeeded, 1, "errors: {:?}", out_untok.errors);
        assert_eq!(out_untok.failed, 0);
        assert!(!src_untok.exists());
        assert!(coord.db.get_node("up_node_3").await.unwrap().is_some());
        assert!(rclone_hits.load(Ordering::SeqCst) >= 1);

        // Unlink error after SQLite commit increments out.failed and records error in out.errors.
        let read_src = media_root.join("readable.srt");
        std::fs::write(&read_src, b"hello").unwrap();
        let missing_unlink_path = media_root.join("already_missing_unlink_target.srt");
        let acc = coord.db.get_account("acc_up").await.unwrap().unwrap();
        let mut out_unlink = FmOpResult {
            succeeded: 0,
            failed: 0,
            messages: Vec::new(),
            errors: Vec::new(),
        };
        let _hints = execute_local_upload_jobs(
            &coord,
            CloudWritePool {
                drive_id: "drv_up".into(),
                accts: vec![acc],
                pool_key: "drv_up".into(),
                strategy: PoolScheduleStrategy::RoundRobin,
                cooldown_secs: 10,
            },
            "fld_dst",
            true,
            vec![LocalUploadJob {
                read_path: read_src,
                unlink_path: missing_unlink_path,
                fname: "readable.srt".into(),
            }],
            &mut out_unlink,
        )
        .await
        .unwrap();
        assert_eq!(out_unlink.succeeded, 0);
        assert_eq!(out_unlink.failed, 1);
        assert!(
            out_unlink
                .errors
                .iter()
                .any(|e| e.contains("删除本地源文件")),
            "unlink error must be surfaced in out.errors, got: {:?}",
            out_unlink.errors
        );
        assert!(coord.db.get_node("up_node_4").await.unwrap().is_some());

        srv.abort();
        coord.shutdown_log_writer().await;
    }
}
