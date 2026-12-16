use super::super::security::validate_single_name;
use super::super::types::{FmBatchRenamePreviewRow, FmOpResult};
use super::super::{
    ensure_cloud_item_mutable_in_drive, notify_rclone_paths, resolve_drive_writable_pool_or_err,
};
use crate::engine::{ReconcileOutcome, SyncCoordinator};
use crate::integrations::RcloneRefreshHint;
use crate::models::{CloudNode, GoogleAccount};
use anyhow::{anyhow, Result};
use std::collections::{HashMap, HashSet};
use std::sync::Arc;
use tokio::sync::Semaphore;
use tokio::task::JoinHandle;

type CloudRenameItem = (
    usize,
    String,
    String,
    String,
    Option<CloudNode>,
    Option<String>,
);
type CloudRenameOutcome =
    std::result::Result<(String, String, String, Option<CloudNode>, Option<String>), String>;

pub(super) async fn rename_cloud_item(
    coord: &SyncCoordinator,
    drive_id: &str,
    item_id: &str,
    new_name: String,
) -> Result<()> {
    let drive_id_q = drive_id.trim().to_string();
    let item_id_q = item_id.to_string();
    let (drive, acc, old_node, old_path) = coord
        .db
        .run_blocking(move |db| {
            let drive = db
                .get_drive(&drive_id_q)?
                .ok_or_else(|| anyhow!("网盘不存在"))?;
            let acc = db
                .get_account(&drive.account_id)?
                .ok_or_else(|| anyhow!("未找到网盘绑定账号"))?;
            let node = ensure_cloud_item_mutable_in_drive(&db, &item_id_q, &drive.drive_id)?;
            let old_path = db.resolve_node_path(&node.id).ok().flatten();
            Ok((drive, acc, node, old_path))
        })
        .await?;
    let (write_accts, _, _, _) =
        resolve_drive_writable_pool_or_err(coord, &drive, &acc, true, "重命名云端文件").await?;
    let write_acc = &write_accts[0];

    coord
        .gdrive
        .rename_file(write_acc, &old_node.id, &new_name)
        .await?;
    let outcome = coord
        .reconcile_drive_after_cloud_mutation(&drive.drive_id, "FileManagerRename", 1)
        .await?;
    if outcome.should_write_sqlite_fallback() {
        let item_id_w = old_node.id.clone();
        let new_name_w = new_name.clone();
        let new_path = {
            let drive_lock = coord.lock_for_drive(&drive.drive_id);
            let _guard = drive_lock.lock().await;
            coord
                .db
                .run_blocking_write(move |db| {
                    db.update_node_name(&item_id_w, &new_name_w)?;
                    db.resolve_node_path(&item_id_w)
                })
                .await?
        };
        let mut hints = Vec::new();
        push_rename_hints(&mut hints, old_path, new_path, old_node.is_dir);
        notify_rclone_paths(coord, hints).await;
    }
    Ok(())
}

pub(super) async fn collect_cloud_siblings(
    coord: &SyncCoordinator,
    drive_id: &str,
    parent_ids: HashSet<String>,
) -> Result<HashMap<String, HashSet<String>>> {
    let drive_id_q = drive_id.trim().to_string();
    coord
        .db
        .run_blocking(move |db| {
            let mut map: HashMap<String, HashSet<String>> = HashMap::new();
            for pid in parent_ids {
                let mut set = HashSet::new();
                if let Ok(children) = db.browse_children(&drive_id_q, &pid) {
                    for ch in children {
                        set.insert(ch.name);
                    }
                }
                map.insert(pid, set);
            }
            Ok(map)
        })
        .await
}

fn push_rename_hints(
    hints: &mut Vec<RcloneRefreshHint>,
    old_path: Option<String>,
    new_path: Option<String>,
    is_dir: bool,
) {
    if let Some(op) = old_path {
        hints.push(RcloneRefreshHint {
            path: op,
            is_dir,
            is_deleted: true,
        });
    }
    if let Some(np) = new_path {
        hints.push(RcloneRefreshHint {
            path: np,
            is_dir,
            is_deleted: false,
        });
    }
}

async fn prepare_cloud_batch_items(
    coord: &SyncCoordinator,
    active: &[&FmBatchRenamePreviewRow],
    out: &mut FmOpResult,
) -> Result<Vec<CloudRenameItem>> {
    let mut valid_rows = Vec::new();
    for (idx, row) in active.iter().enumerate() {
        let Ok(clean_new) = validate_single_name(&row.new_name) else {
            out.failed += 1;
            out.errors.push(format!("非法文件名 '{}'", row.new_name));
            continue;
        };
        valid_rows.push((
            idx,
            row.id.trim().to_string(),
            row.old_name.clone(),
            clean_new,
        ));
    }
    coord
        .db
        .run_blocking(move |db| {
            let mut prepared = Vec::with_capacity(valid_rows.len());
            for (idx, id, old_name, clean_new) in valid_rows {
                let old_node = db.get_node(&id).ok().flatten();
                let old_p = db.resolve_node_path(&id).ok().flatten();
                prepared.push((idx, id, old_name, clean_new, old_node, old_p));
            }
            Ok(prepared)
        })
        .await
}

async fn spawn_cloud_rename_tasks(
    coord: &SyncCoordinator,
    write_pool: Arc<Vec<GoogleAccount>>,
    prepared: Vec<CloudRenameItem>,
    streams: usize,
) -> Result<Vec<JoinHandle<CloudRenameOutcome>>> {
    let sem = Arc::new(Semaphore::new(streams));
    let mut handles = Vec::with_capacity(prepared.len());
    for (idx, id, old_name, clean_new, old_node, old_p) in prepared {
        let permit = sem.clone().acquire_owned().await?;
        let gdrive = coord.gdrive.clone();
        let w_acc = write_pool[idx % write_pool.len()].clone();
        handles.push(tokio::spawn(async move {
            let _permit = permit;
            match gdrive.rename_file(&w_acc, &id, &clean_new).await {
                Ok(_) => Ok((id, old_name, clean_new, old_node, old_p)),
                Err(e) => Err(format!("{} -> {}: {}", old_name, clean_new, e)),
            }
        }));
    }
    Ok(handles)
}

async fn collect_cloud_rename_results(
    coord: &SyncCoordinator,
    drive_id: &str,
    handles: Vec<JoinHandle<CloudRenameOutcome>>,
    out: &mut FmOpResult,
) -> Vec<RcloneRefreshHint> {
    let mut succeeded_items = Vec::new();
    for h in handles {
        match h.await {
            Ok(Ok(item)) => succeeded_items.push(item),
            Ok(Err(e)) => {
                out.failed += 1;
                out.errors.push(e);
            }
            Err(e) => {
                out.failed += 1;
                out.errors.push(format!("重命名任务异常: {}", e));
            }
        }
    }
    if succeeded_items.is_empty() {
        return Vec::new();
    }

    for (_, old_name, clean_new, _, _) in &succeeded_items {
        out.succeeded += 1;
        out.messages.push(format!("{} -> {}", old_name, clean_new));
    }

    let mut hints = Vec::new();
    match coord
        .reconcile_drive_after_cloud_mutation(
            drive_id,
            "FileManagerBatchRename",
            succeeded_items.len(),
        )
        .await
    {
        Ok(
            ReconcileOutcome::Committed
            | ReconcileOutcome::Deferred
            | ReconcileOutcome::FallbackRequired,
        ) => {}
        Ok(ReconcileOutcome::Untokenized) => {
            let updates: Vec<(String, String)> = succeeded_items
                .iter()
                .map(|(id, _, clean_new, _, _)| (id.clone(), clean_new.clone()))
                .collect();
            let db_res = {
                let drive_lock = coord.lock_for_drive(drive_id);
                let _guard = drive_lock.lock().await;
                coord
                    .db
                    .update_nodes_name_and_resolve_paths_batch(&updates)
                    .await
            };
            match db_res {
                Ok(mut new_paths) => {
                    for (id, _, _, old_node, old_p) in succeeded_items {
                        let new_p = new_paths.remove(&id).flatten();
                        let is_dir = old_node.as_ref().map(|n| n.is_dir).unwrap_or(false);
                        push_rename_hints(&mut hints, old_p, new_p, is_dir);
                    }
                }
                Err(e) => {
                    out.errors.push(format!("更新本地目录树失败: {}", e));
                }
            }
        }
        Err(e) => {
            out.errors.push(format!("批量重命名后同步追平失败: {}", e));
        }
    }
    hints
}

pub(super) async fn execute_cloud_batch_rename(
    coord: &SyncCoordinator,
    drive_id: &str,
    active: &[&FmBatchRenamePreviewRow],
    mut out: FmOpResult,
) -> Result<FmOpResult> {
    let drive_id_q = drive_id.trim().to_string();
    let active_ids: Vec<String> = active.iter().map(|r| r.id.clone()).collect();
    let (drive, acc) = coord
        .db
        .run_blocking(move |db| {
            let drive = db
                .get_drive(&drive_id_q)?
                .ok_or_else(|| anyhow!("网盘不存在"))?;
            let acc = db
                .get_account(&drive.account_id)?
                .ok_or_else(|| anyhow!("未找到网盘绑定账号"))?;
            for id in &active_ids {
                let _ = ensure_cloud_item_mutable_in_drive(&db, id, &drive.drive_id)?;
            }
            Ok((drive, acc))
        })
        .await?;
    let (write_pool, _, _, _) =
        resolve_drive_writable_pool_or_err(coord, &drive, &acc, true, "批量重命名云端文件").await?;
    let streams =
        crate::gdrive::auto_cloud_write_streams(write_pool.len(), 0).min(active.len().max(1));
    let prepared = prepare_cloud_batch_items(coord, active, &mut out).await?;
    let handles = spawn_cloud_rename_tasks(coord, Arc::new(write_pool), prepared, streams).await?;
    let hints = collect_cloud_rename_results(coord, &drive.drive_id, handles, &mut out).await;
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
        extract::Path,
        routing::{get, patch, post},
        Json, Router,
    };
    use chrono::Utc;
    use std::sync::atomic::{AtomicUsize, Ordering};

    #[tokio::test]
    async fn test_cloud_rename_preserves_tokenized_single_writer_and_updates_untokenized() {
        let tmp = tempfile::TempDir::new().unwrap();
        let db = Database::open(&tmp.path().join("fm_rename_fallback.db")).unwrap();
        let rclone_hits = Arc::new(AtomicUsize::new(0));
        let rclone_hits_c = Arc::clone(&rclone_hits);
        let cas_seq = Arc::new(AtomicUsize::new(0));
        let cas_seq_c = Arc::clone(&cas_seq);
        let db_c = db.clone();

        let app = Router::new()
            .route(
                "/drive/v3/files/:id",
                patch(
                    |Path(id): Path<String>| async move { Json(serde_json::json!({ "id": id })) },
                ),
            )
            .route(
                "/drive/v3/changes",
                get(move || {
                    let cas_seq = Arc::clone(&cas_seq_c);
                    let db = db_c.clone();
                    async move {
                        let seq = cas_seq.fetch_add(1, Ordering::SeqCst) + 1;
                        let bumped = format!("tok_ren_race_{}", seq);
                        let _ = db.refresh_drive_stats_and_token("drv_ren", &bumped).await;
                        Json(serde_json::json!({
                            "newStartPageToken": format!("tok_ren_next_{}", seq),
                            "changes": [{
                                "fileId": "f_cas",
                                "removed": false,
                                "file": {
                                    "id": "f_cas",
                                    "name": "Cas.mkv",
                                    "mimeType": "video/x-matroska",
                                    "parents": ["drv_ren"],
                                    "size": "1024",
                                    "md5Checksum": "md5_cas",
                                    "modifiedTime": "2026-01-01T00:00:00Z",
                                    "trashed": false
                                }
                            }]
                        }))
                    }
                }),
            )
            .route(
                "/vfs/refresh",
                post(move || {
                    let hits = Arc::clone(&rclone_hits_c);
                    async move {
                        hits.fetch_add(1, Ordering::SeqCst);
                        Json(serde_json::json!({ "result": {} }))
                    }
                }),
            );

        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let base_url = format!("http://{}", listener.local_addr().unwrap());
        let srv = tokio::spawn(async move {
            let _ = axum::serve(listener, app).await;
        });

        let acc = GoogleAccount {
            id: "acc_ren".into(),
            name: "RenAcc".into(),
            email: "ren@example.com".into(),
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
            drive_id: "drv_ren".into(),
            account_id: acc.id.clone(),
            watch_account_id: String::new(),
            pool_id: String::new(),
            pull_concurrency_mode: "auto".into(),
            pull_concurrency: 0,
            pull_stream_cap: 0,
            pull_calibrated_at: None,
            drive_name: "RenDrive".into(),
            remark: String::new(),
            is_team_drive: true,
            start_page_token: "tok_ren_1".into(),
            watch_channel_id: String::new(),
            watch_resource_id: String::new(),
            watch_expiration: None,
            total_nodes: 2,
            last_full_sync_at: None,
            last_inc_sync_at: None,
        })
        .await
        .unwrap();

        let mk_file = |id: &str, name: &str| CloudNode {
            id: id.into(),
            drive_id: "drv_ren".into(),
            parent_id: "drv_ren".into(),
            name: name.into(),
            mime_type: "video/x-matroska".into(),
            is_dir: false,
            size: 1024,
            md5_checksum: String::new(),
            modified_time: 100,
            shortcut_target_id: String::new(),
            shortcut_target_mime: String::new(),
            trashed: false,
        };
        db.upsert_nodes_batch(&[
            mk_file("ren_1", "OldOne.mkv"),
            mk_file("ren_2", "OldTwo.mkv"),
        ])
        .await
        .unwrap();

        let mut cfg = db.load_config().unwrap();
        cfg.rclone_targets.push(RcloneTarget {
            id: "rc_ren".into(),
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
        gdrive.seed_test_access_token(&acc.id, "tok_ren");
        let coord = SyncCoordinator::new(db.clone(), gdrive, IntegrationDispatcher::new().unwrap());

        // Tokenized drive with CAS exhaustion must leave gd_nodes untouched.
        rename_cloud_item(&coord, "drv_ren", "ren_1", "NewOne.mkv".into())
            .await
            .unwrap();
        assert_eq!(
            db.get_node("ren_1").await.unwrap().unwrap().name,
            "OldOne.mkv"
        );
        assert_eq!(rclone_hits.load(Ordering::SeqCst), 0);

        let row = FmBatchRenamePreviewRow {
            id: "ren_2".into(),
            old_name: "OldTwo.mkv".into(),
            new_name: "NewTwo.mkv".into(),
            changed: true,
            conflict: None,
        };
        let batch_out = execute_cloud_batch_rename(
            &coord,
            "drv_ren",
            &[&row],
            FmOpResult {
                succeeded: 0,
                failed: 0,
                messages: Vec::new(),
                errors: Vec::new(),
            },
        )
        .await
        .unwrap();
        assert_eq!(batch_out.succeeded, 1);
        assert_eq!(
            db.get_node("ren_2").await.unwrap().unwrap().name,
            "OldTwo.mkv"
        );
        assert_eq!(rclone_hits.load(Ordering::SeqCst), 0);

        // Untokenized drive runs locked SQLite fallback and Rclone refresh hints.
        let mut drive = db.get_drive("drv_ren").await.unwrap().unwrap();
        drive.start_page_token = String::new();
        db.upsert_drive(&drive).await.unwrap();

        let before = rclone_hits.load(Ordering::SeqCst);
        rename_cloud_item(&coord, "drv_ren", "ren_1", "NewOne.mkv".into())
            .await
            .unwrap();
        assert_eq!(
            db.get_node("ren_1").await.unwrap().unwrap().name,
            "NewOne.mkv"
        );
        assert!(rclone_hits.load(Ordering::SeqCst) > before);

        let before = rclone_hits.load(Ordering::SeqCst);
        let batch_out_untok = execute_cloud_batch_rename(
            &coord,
            "drv_ren",
            &[&row],
            FmOpResult {
                succeeded: 0,
                failed: 0,
                messages: Vec::new(),
                errors: Vec::new(),
            },
        )
        .await
        .unwrap();
        assert_eq!(batch_out_untok.succeeded, 1);
        assert_eq!(
            db.get_node("ren_2").await.unwrap().unwrap().name,
            "NewTwo.mkv"
        );
        assert!(rclone_hits.load(Ordering::SeqCst) > before);

        srv.abort();
        coord.shutdown_log_writer().await;
    }
}
