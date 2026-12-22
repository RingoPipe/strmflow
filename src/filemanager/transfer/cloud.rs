use super::super::security::ACCESS_DENIED_PREFIX;
use super::super::types::{FmEntry, FmOpResult, FmTransferReq};
use super::super::{
    ensure_cloud_item_mutable_in_drive, ensure_cloud_node_belongs_to_drive, notify_rclone_paths,
    resolve_cloud_folder_in_drive, resolve_drive_writable_pool_or_err, validate_cloud_id,
    CloudWritePool,
};
use super::cloud_copy::copy_cloud_items_batch;
use crate::db::CloudTransferDbBatch;
use crate::engine::{ReconcileOutcome, SyncCoordinator};
use crate::integrations::RcloneRefreshHint;
use crate::models::{CloudNode, DriveRecord};
use anyhow::{anyhow, bail, Result};
use futures::stream::{self, StreamExt};
use std::collections::{HashMap, HashSet};

pub(super) struct CloudTransferContext {
    pub(super) dst_drive: DriveRecord,
    pub(super) dst_write_pool: CloudWritePool,
    pub(super) src_trash_pool: Option<CloudWritePool>,
    pub(super) dst_fid: String,
    pub(super) same_drive: bool,
}

pub(super) async fn mkdir_cloud(
    coord: &SyncCoordinator,
    drive_id: &str,
    parent_id: &str,
    name: String,
) -> Result<FmEntry> {
    let drive_id_q = drive_id.trim().to_string();
    let parent_id_q = parent_id.to_string();
    let (drive, acc, pid) = coord
        .db
        .run_blocking(move |db| {
            let drive = db
                .get_drive(&drive_id_q)?
                .ok_or_else(|| anyhow!("网盘不存在"))?;
            let acc = db
                .get_account(&drive.account_id)?
                .ok_or_else(|| anyhow!("未找到网盘绑定账号"))?;
            let pid = resolve_cloud_folder_in_drive(&db, &parent_id_q, &drive.drive_id)?;
            Ok((drive, acc, pid))
        })
        .await?;
    let write_pool =
        resolve_drive_writable_pool_or_err(coord, &drive, &acc, false, "创建云端文件夹").await?;
    let node = coord
        .gdrive
        .pool()
        .create_folder_pooled(
            crate::gdrive::PoolCallCtx {
                candidates: &write_pool.accts,
                pool_key: &write_pool.pool_key,
                strategy: write_pool.strategy,
                cooldown_base_secs: write_pool.cooldown_secs,
            },
            &write_pool.drive_id,
            &pid,
            &name,
        )
        .await?;
    let should_fallback = match coord
        .reconcile_drive_after_cloud_mutation(&drive.drive_id, "FileManagerMkdir", 1)
        .await
    {
        Ok(outcome) => outcome.should_write_sqlite_fallback(),
        Err(e) => {
            coord.emit_log(
                "WARN",
                "FileManager",
                format!(
                    "云端文件夹 '{}' ({}) 已创建，但创建后同步追平失败: {}",
                    node.name, node.id, e
                ),
            );
            false
        }
    };
    let full_p_opt = if !should_fallback {
        let node_id_q = node.id.clone();
        coord
            .db
            .run_blocking(move |db| db.resolve_node_path(&node_id_q))
            .await?
    } else {
        let node_for_db = node.clone();
        let drive_id_w = drive.drive_id.clone();
        let drive_lock = coord.lock_for_drive(&drive.drive_id);
        let full_p = {
            let _guard = drive_lock.lock().await;
            coord
                .db
                .run_blocking_write(move |db| {
                    db.upsert_node(&node_for_db)?;
                    db.refresh_drive_node_count(&drive_id_w)?;
                    db.resolve_node_path(&node_for_db.id)
                })
                .await?
        };
        if let Some(ref p) = full_p {
            notify_rclone_paths(
                coord,
                vec![RcloneRefreshHint {
                    path: p.clone(),
                    is_dir: true,
                    is_deleted: false,
                }],
            )
            .await;
        }
        full_p
    };
    let path = full_p_opt.unwrap_or_else(|| format!("/{}/{}", drive.drive_name, name));
    Ok(FmEntry {
        id: node.id,
        name: node.name,
        path,
        parent_id: pid,
        is_dir: true,
        size: 0,
        modified_time: node.modified_time,
        ext: String::new(),
        media_kind: "dir".into(),
        strm_target: None,
    })
}

pub(super) async fn delete_cloud_items(
    coord: &SyncCoordinator,
    drive_id: &str,
    item_ids: &[String],
    mut out: FmOpResult,
) -> Result<FmOpResult> {
    let drive_id_q = drive_id.trim().to_string();
    let item_ids_q = item_ids.to_vec();
    let (drive, acc, item_meta) = coord
        .db
        .run_blocking(move |db| {
            let drive = db
                .get_drive(&drive_id_q)?
                .ok_or_else(|| anyhow!("网盘不存在"))?;
            let acc = db
                .get_account(&drive.account_id)?
                .ok_or_else(|| anyhow!("未找到网盘绑定账号"))?;
            let mut item_meta = Vec::with_capacity(item_ids_q.len());
            for id in item_ids_q {
                let node = ensure_cloud_item_mutable_in_drive(&db, &id, &drive.drive_id)?;
                let old_p = db.resolve_node_path(&node.id).ok().flatten();
                item_meta.push((node, old_p));
            }
            Ok((drive, acc, item_meta))
        })
        .await?;
    let write_pool =
        resolve_drive_writable_pool_or_err(coord, &drive, &acc, true, "删除云端文件").await?;
    let streams = crate::gdrive::auto_cloud_write_streams(write_pool.accts.len(), 0)
        .min(item_meta.len())
        .max(1);

    let mut trash_stream = stream::iter(item_meta)
        .map(|(node_owned, old_p)| {
            let write_pool = &write_pool;
            async move {
                let id_owned = node_owned.id.clone();
                match coord
                    .gdrive
                    .pool()
                    .trash_file_pooled(
                        &write_pool.accts,
                        &write_pool.pool_key,
                        write_pool.strategy,
                        write_pool.cooldown_secs,
                        &write_pool.drive_id,
                        &id_owned,
                    )
                    .await
                {
                    Ok(_) => Ok((node_owned, old_p)),
                    Err(e) => Err(format!("回收 '{}' 失败: {}", id_owned, e)),
                }
            }
        })
        .buffer_unordered(streams);

    let mut hints = Vec::new();
    let mut deleted_dir_ids = Vec::new();
    let mut deleted_file_ids = Vec::new();
    while let Some(res) = trash_stream.next().await {
        match res {
            Ok((node, old_p)) => {
                if node.is_dir {
                    deleted_dir_ids.push(node.id.clone());
                } else {
                    deleted_file_ids.push(node.id.clone());
                }
                if let Some(ref op) = old_p {
                    hints.push(RcloneRefreshHint {
                        path: op.clone(),
                        is_dir: node.is_dir,
                        is_deleted: true,
                    });
                    out.messages.push(format!("已移入回收站 {}", op));
                } else {
                    out.messages.push(format!("已移入回收站 {}", node.id));
                }
                out.succeeded += 1;
            }
            Err(e) => {
                out.failed += 1;
                out.errors.push(e);
            }
        }
    }
    let deleted_count = deleted_dir_ids.len() + deleted_file_ids.len();
    if deleted_count > 0 {
        match coord
            .reconcile_drive_after_cloud_mutation(
                &drive.drive_id,
                "FileManagerDelete",
                deleted_count,
            )
            .await
        {
            Ok(
                ReconcileOutcome::Committed
                | ReconcileOutcome::Deferred
                | ReconcileOutcome::FallbackRequired,
            ) => {}
            Ok(ReconcileOutcome::Untokenized) => {
                let db_res = {
                    let drive_lock = coord.lock_for_drive(&drive.drive_id);
                    let _guard = drive_lock.lock().await;
                    coord
                        .db
                        .commit_incremental_batch(
                            &drive.drive_id,
                            &[],
                            &deleted_dir_ids,
                            &deleted_file_ids,
                            None,
                        )
                        .await
                };
                if let Err(e) = db_res {
                    out.errors.push(format!("更新本地目录树失败: {}", e));
                }
                notify_rclone_paths(coord, hints).await;
            }
            Err(e) => {
                out.errors.push(format!("删除后同步追平失败: {}", e));
            }
        }
    }
    Ok(out)
}

async fn resolve_cloud_transfer_context(
    coord: &SyncCoordinator,
    req: &FmTransferReq,
    is_move: bool,
) -> Result<CloudTransferContext> {
    let src_drive_id = req.src_drive_id.trim();
    let dst_drive_id = req.dst_drive_id.trim();
    let mutates_source = is_move || req.delete_source;
    if mutates_source && src_drive_id.is_empty() {
        bail!(
            "{}移动或删除源云端文件时必须指定源网盘",
            ACCESS_DENIED_PREFIX
        );
    }
    let dst_drive_id_q = dst_drive_id.to_string();
    let src_drive_id_q = src_drive_id.to_string();
    let dst_folder_id_q = req.dst_folder_id.clone();
    let (dst_drive, dst_acc, dst_fid, src_pair) = coord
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
            let same_drive = !src_drive_id_q.is_empty() && src_drive_id_q == dst_drive.drive_id;
            let src_pair = if mutates_source && !same_drive {
                let src_drive = db
                    .get_drive(&src_drive_id_q)?
                    .ok_or_else(|| anyhow!("源网盘不存在"))?;
                let src_acc = db
                    .get_account(&src_drive.account_id)?
                    .ok_or_else(|| anyhow!("未找到源网盘账号"))?;
                Some((src_drive, src_acc))
            } else {
                None
            };
            Ok((dst_drive, dst_acc, dst_fid, src_pair))
        })
        .await?;

    let same_drive = !src_drive_id.is_empty() && src_drive_id == dst_drive.drive_id;
    let dst_require_trash_move = mutates_source && same_drive;
    let action_desc = if is_move {
        "移动云端文件"
    } else {
        "复制云端文件"
    };
    let dst_write_pool = resolve_drive_writable_pool_or_err(
        coord,
        &dst_drive,
        &dst_acc,
        dst_require_trash_move,
        action_desc,
    )
    .await?;

    let src_trash_pool = if !mutates_source {
        None
    } else if same_drive {
        Some(dst_write_pool.clone())
    } else {
        let (src_drive, src_acc) = src_pair.ok_or_else(|| anyhow!("源网盘不存在"))?;
        Some(
            resolve_drive_writable_pool_or_err(coord, &src_drive, &src_acc, true, "删除源云端文件")
                .await?,
        )
    };
    Ok(CloudTransferContext {
        dst_drive,
        dst_write_pool,
        src_trash_pool,
        dst_fid,
        same_drive,
    })
}

async fn load_and_verify_transfer_nodes(
    coord: &SyncCoordinator,
    src_drive_id: &str,
    item_ids: &[String],
    mutates_source: bool,
) -> Result<HashMap<String, (CloudNode, Option<String>)>> {
    let src_drive_id_check = src_drive_id.to_string();
    let item_ids_check = item_ids.to_vec();
    coord
        .db
        .run_blocking(move |db| {
            if !src_drive_id_check.is_empty() {
                // Upfront validate every source ID and batch-load all nodes in one SQLite read
                // so spoofed or cross-drive IDs fail before any Drive write runs.
                let mut validated_ids = Vec::with_capacity(item_ids_check.len());
                for raw_id in &item_ids_check {
                    let clean_id = validate_cloud_id(raw_id, "云端节点 ID")?;
                    if mutates_source
                        && (clean_id == src_drive_id_check || clean_id.eq_ignore_ascii_case("root"))
                    {
                        bail!(
                            "{}禁止重命名或删除网盘根目录 '{}'",
                            ACCESS_DENIED_PREFIX,
                            clean_id
                        );
                    }
                    validated_ids.push(clean_id);
                }
                if validated_ids.is_empty() {
                    return Ok(HashMap::new());
                }
                let id_refs: Vec<&str> = validated_ids.iter().map(String::as_str).collect();
                let nodes_map = db.get_nodes_with_paths_batch(&id_refs)?;
                for clean_id in &validated_ids {
                    let (node, _) = nodes_map.get(clean_id).ok_or_else(|| {
                        anyhow!(
                            "{}云端节点 '{}' 不存在或未同步到网盘 '{}'",
                            ACCESS_DENIED_PREFIX,
                            clean_id,
                            src_drive_id_check
                        )
                    })?;
                    ensure_cloud_node_belongs_to_drive(node, &src_drive_id_check)?;
                }
                return Ok(nodes_map);
            }

            let clean_ids: Vec<String> = item_ids_check
                .iter()
                .map(|id| id.trim().to_string())
                .filter(|id| !id.is_empty())
                .collect();
            if clean_ids.is_empty() {
                return Ok(HashMap::new());
            }
            let id_refs: Vec<&str> = clean_ids.iter().map(String::as_str).collect();
            db.get_nodes_with_paths_batch(&id_refs)
        })
        .await
}

async fn move_cloud_items_same_drive_batch(
    coord: &SyncCoordinator,
    ctx: &CloudTransferContext,
    item_ids: &[String],
    nodes_map: &HashMap<String, (CloudNode, Option<String>)>,
    hints: &mut Vec<RcloneRefreshHint>,
    out: &mut FmOpResult,
) {
    let mut move_jobs: Vec<(CloudNode, Option<String>)> = Vec::new();
    let mut seen_ids: HashSet<String> = HashSet::new();
    for id in item_ids {
        let clean_id = id.trim();
        let Some((node, old_p)) = nodes_map.get(clean_id) else {
            out.failed += 1;
            out.errors.push(format!("未找到云端节点 {}", clean_id));
            continue;
        };
        if node.parent_id == ctx.dst_fid
            || node.id == ctx.dst_fid
            || !seen_ids.insert(node.id.clone())
        {
            continue;
        }
        move_jobs.push((node.clone(), old_p.clone()));
    }
    if move_jobs.is_empty() {
        return;
    }

    let max_streams =
        crate::gdrive::auto_cloud_write_streams(ctx.dst_write_pool.accts.len(), 0).max(1);
    let concurrency = max_streams.min(move_jobs.len()).max(1);
    let pool_ctx = ctx.dst_write_pool.call_ctx();

    let mut move_stream = stream::iter(move_jobs)
        .map(|(node, old_p)| async move {
            match coord
                .gdrive
                .pool()
                .move_file_parent_pooled(
                    pool_ctx,
                    &ctx.dst_drive.drive_id,
                    &node.id,
                    &node.parent_id,
                    &ctx.dst_fid,
                )
                .await
            {
                Ok(_) => Ok((node, old_p)),
                Err(e) => Err(format!("移动 '{}' 失败: {}", node.name, e)),
            }
        })
        .buffer_unordered(concurrency);

    let mut succeeded_moves: Vec<(CloudNode, Option<String>)> = Vec::new();
    while let Some(res) = move_stream.next().await {
        match res {
            Ok(item) => succeeded_moves.push(item),
            Err(e) => {
                out.failed += 1;
                out.errors.push(e);
            }
        }
    }
    if succeeded_moves.is_empty() {
        return;
    }

    for (node, _) in &succeeded_moves {
        out.succeeded += 1;
        out.messages.push(format!("已移动 {}", node.name));
    }

    match coord
        .reconcile_drive_after_cloud_mutation(
            &ctx.dst_drive.drive_id,
            "FileManagerMove",
            succeeded_moves.len(),
        )
        .await
    {
        Ok(
            ReconcileOutcome::Committed
            | ReconcileOutcome::Deferred
            | ReconcileOutcome::FallbackRequired,
        ) => {}
        Ok(ReconcileOutcome::Untokenized) => {
            let mut db_batch = CloudTransferDbBatch {
                parent_updates: Vec::with_capacity(succeeded_moves.len()),
                refresh_drive_ids: vec![ctx.dst_drive.drive_id.clone()],
                resolve_path_ids: Vec::with_capacity(succeeded_moves.len()),
                ..Default::default()
            };
            for (node, _) in &succeeded_moves {
                db_batch
                    .parent_updates
                    .push((node.id.clone(), ctx.dst_fid.clone()));
                db_batch.resolve_path_ids.push(node.id.clone());
            }
            let db_res = {
                let drive_lock = coord.lock_for_drive(&ctx.dst_drive.drive_id);
                let _guard = drive_lock.lock().await;
                coord.db.commit_cloud_transfer_batch(db_batch).await
            };
            match db_res {
                Ok(mut new_paths) => {
                    for (node, old_p) in succeeded_moves {
                        let new_p = new_paths.remove(&node.id).flatten();
                        if let Some(op) = old_p {
                            hints.push(RcloneRefreshHint {
                                path: op,
                                is_dir: node.is_dir,
                                is_deleted: true,
                            });
                        }
                        if let Some(np) = new_p {
                            hints.push(RcloneRefreshHint {
                                path: np,
                                is_dir: node.is_dir,
                                is_deleted: false,
                            });
                        }
                    }
                }
                Err(e) => {
                    out.errors.push(format!("更新本地目录树失败: {}", e));
                }
            }
        }
        Err(e) => {
            out.errors.push(format!("移动后同步追平失败: {}", e));
        }
    }
}

pub(super) async fn transfer_cloud_to_cloud(
    coord: &SyncCoordinator,
    req: &FmTransferReq,
    is_move: bool,
    mut out: FmOpResult,
) -> Result<FmOpResult> {
    let ctx = resolve_cloud_transfer_context(coord, req, is_move).await?;
    let nodes_map = load_and_verify_transfer_nodes(
        coord,
        req.src_drive_id.trim(),
        &req.item_ids,
        is_move || req.delete_source,
    )
    .await?;

    let mut hints = Vec::new();
    if is_move && ctx.same_drive {
        move_cloud_items_same_drive_batch(
            coord,
            &ctx,
            &req.item_ids,
            &nodes_map,
            &mut hints,
            &mut out,
        )
        .await;
    } else {
        copy_cloud_items_batch(coord, &ctx, &req.item_ids, &nodes_map, &mut hints, &mut out).await;
    }
    notify_rclone_paths(coord, hints).await;
    Ok(out)
}

#[cfg(test)]
#[allow(clippy::too_many_lines)]
mod tests {
    use super::*;
    use crate::db::Database;
    use crate::models::{AccountPool, GoogleAccount, GoogleAuthType, PoolScheduleStrategy};
    use axum::{
        extract::Path as AxumPath,
        http::{HeaderMap, StatusCode},
        routing::patch,
        Json, Router,
    };
    use parking_lot::Mutex;
    use std::sync::atomic::{AtomicUsize, Ordering};
    use std::sync::Arc;
    use std::time::Duration;

    #[tokio::test]
    async fn test_same_drive_move_pooled_skips_noop_distributes_and_emits_hints() {
        let tmp = tempfile::tempdir().unwrap();
        let db = Database::open(&tmp.path().join("same_drive_move.db")).unwrap();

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
            qps_limit: Some(200.0),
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
            id: "pool_move".into(),
            name: "MovePool".into(),
            description: String::new(),
            account_ids: vec![acc_w1.id.clone(), acc_w2.id.clone()],
            strategy: PoolScheduleStrategy::LeastInflight,
            max_concurrency: 8,
            cooldown_base_secs: 5,
            created_at: chrono::Utc::now(),
        };
        db.upsert_pool(&pool).await.unwrap();

        let drive = DriveRecord {
            drive_id: "drv_mv".into(),
            drive_name: "MoveDrive".into(),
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
        };
        db.upsert_drive(&drive).await.unwrap();

        let make_node = |id: &str, parent_id: &str, name: &str, is_dir: bool| CloudNode {
            id: id.into(),
            drive_id: "drv_mv".into(),
            parent_id: parent_id.into(),
            name: name.into(),
            mime_type: if is_dir {
                "application/vnd.google-apps.folder".into()
            } else {
                "video/x-matroska".into()
            },
            is_dir,
            size: if is_dir { 0 } else { 1024 },
            md5_checksum: String::new(),
            modified_time: 1,
            shortcut_target_id: String::new(),
            shortcut_target_mime: String::new(),
            trashed: false,
        };

        let mut nodes = vec![
            make_node("dir_src", "drv_mv", "Src", true),
            make_node("dir_dst", "drv_mv", "Dst", true),
            make_node("already_in_dst", "dir_dst", "Already.mkv", false),
        ];
        let mut item_ids = vec!["dir_dst".to_string(), "already_in_dst".to_string()];
        for i in 0..8usize {
            let fid = format!("mv_file_{}", i);
            nodes.push(make_node(
                &fid,
                "dir_src",
                &format!("Ep{:02}.mkv", i),
                false,
            ));
            item_ids.push(fid);
        }
        db.replace_drive_tree(&drive, &nodes).await.unwrap();

        let seen_tokens = Arc::new(Mutex::new(HashSet::<String>::new()));
        let moved_ids = Arc::new(Mutex::new(Vec::<String>::new()));
        let in_flight = Arc::new(AtomicUsize::new(0));
        let max_in_flight = Arc::new(AtomicUsize::new(0));

        let app = Router::new().route(
            "/drive/v3/files/:id",
            patch({
                let tokens = seen_tokens.clone();
                let moved = moved_ids.clone();
                let cur = in_flight.clone();
                let mx = max_in_flight.clone();
                move |AxumPath(id): AxumPath<String>, headers: HeaderMap| {
                    let tokens = tokens.clone();
                    let moved = moved.clone();
                    let cur = cur.clone();
                    let mx = mx.clone();
                    async move {
                        let now = cur.fetch_add(1, Ordering::SeqCst) + 1;
                        mx.fetch_max(now, Ordering::SeqCst);
                        if let Some(auth) = headers
                            .get(axum::http::header::AUTHORIZATION)
                            .and_then(|v| v.to_str().ok())
                        {
                            tokens.lock().insert(auth.to_string());
                        }
                        tokio::time::sleep(Duration::from_millis(35)).await;
                        moved.lock().push(id.clone());
                        cur.fetch_sub(1, Ordering::SeqCst);
                        (StatusCode::OK, Json(serde_json::json!({ "id": id })))
                    }
                }
            }),
        );

        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr = listener.local_addr().unwrap();
        let srv_handle = tokio::spawn(async move {
            let _ = axum::serve(listener, app).await;
        });

        let base_url = format!("http://{}", addr);
        let gdrive =
            crate::gdrive::GoogleDriveHub::new_with_base_urls("", 200.0, &base_url, &base_url)
                .unwrap();
        gdrive.seed_test_access_token(&acc_w1.id, "tok_w1");
        gdrive.seed_test_access_token(&acc_w2.id, "tok_w2");
        let dispatcher = crate::integrations::IntegrationDispatcher::new().unwrap();
        let coord = SyncCoordinator::new(db.clone(), gdrive, dispatcher);

        let req = FmTransferReq {
            src_medium: "gdrive".into(),
            src_drive_id: "drv_mv".into(),
            item_ids: item_ids.clone(),
            dst_medium: "gdrive".into(),
            dst_drive_id: "drv_mv".into(),
            dst_folder_id: "dir_dst".into(),
            dst_path: String::new(),
            delete_source: false,
        };
        let ctx = resolve_cloud_transfer_context(&coord, &req, true)
            .await
            .unwrap();
        assert_eq!(ctx.dst_write_pool.accts.len(), 2);

        let nodes_map = load_and_verify_transfer_nodes(&coord, "drv_mv", &req.item_ids, true)
            .await
            .unwrap();
        let mut hints = Vec::new();
        let mut out = FmOpResult {
            succeeded: 0,
            failed: 0,
            messages: Vec::new(),
            errors: Vec::new(),
        };
        move_cloud_items_same_drive_batch(
            &coord,
            &ctx,
            &req.item_ids,
            &nodes_map,
            &mut hints,
            &mut out,
        )
        .await;
        srv_handle.abort();

        assert_eq!(out.succeeded, 8);
        assert_eq!(out.failed, 0);
        assert_eq!(moved_ids.lock().len(), 8);
        assert!(
            !moved_ids.lock().contains(&"dir_dst".to_string()),
            "self-parent move must be skipped"
        );
        assert!(
            !moved_ids.lock().contains(&"already_in_dst".to_string()),
            "already-in-target move must be skipped"
        );
        assert_eq!(
            seen_tokens.lock().len(),
            2,
            "same-drive moves must distribute across multiple writable pool accounts"
        );
        assert!(
            max_in_flight.load(Ordering::SeqCst) > 1,
            "same-drive moves must run concurrently"
        );

        for i in 0..8usize {
            let fid = format!("mv_file_{}", i);
            let node = db.get_node(&fid).await.unwrap().unwrap();
            assert_eq!(node.parent_id, "dir_dst");
            let old_path = format!("/MoveDrive/Src/Ep{:02}.mkv", i);
            let new_path = format!("/MoveDrive/Dst/Ep{:02}.mkv", i);
            assert!(
                hints.iter().any(|h| h.path == old_path && h.is_deleted),
                "missing old deleted hint for {}",
                old_path
            );
            assert!(
                hints.iter().any(|h| h.path == new_path && !h.is_deleted),
                "missing new created hint for {}",
                new_path
            );
        }
        assert_eq!(hints.len(), 16);
    }

    #[tokio::test]
    async fn test_cloud_mutations_preserve_tokenized_single_writer_and_update_untokenized() {
        use crate::db::Database;
        use crate::gdrive::GoogleDriveHub;
        use crate::integrations::IntegrationDispatcher;
        use crate::models::{GoogleAuthType, RcloneTarget};
        use axum::{
            extract::Path,
            routing::{get, patch, post},
            Json, Router,
        };
        use chrono::Utc;
        use std::sync::atomic::{AtomicUsize, Ordering};

        let tmp = tempfile::TempDir::new().unwrap();
        let db = Database::open(&tmp.path().join("fm_cloud_fallback.db")).unwrap();
        let rclone_hits = Arc::new(AtomicUsize::new(0));
        let rclone_hits_c = Arc::clone(&rclone_hits);
        let cas_seq = Arc::new(AtomicUsize::new(0));
        let cas_seq_c = Arc::clone(&cas_seq);
        let db_c = db.clone();

        let app = Router::new()
            .route(
                "/drive/v3/files",
                post(|| async {
                    Json(serde_json::json!({
                        "id": "new_dir_1",
                        "name": "CreatedDir",
                        "mimeType": "application/vnd.google-apps.folder",
                        "parents": ["drv_fb"],
                        "modifiedTime": "2026-01-01T00:00:00Z",
                        "trashed": false
                    }))
                }),
            )
            .route(
                "/drive/v3/files/:id",
                patch(|Path(id): Path<String>| async move {
                    Json(serde_json::json!({ "id": id, "trashed": false }))
                }),
            )
            .route(
                "/drive/v3/files/:id/copy",
                post(|| async {
                    Json(serde_json::json!({
                        "id": "copied_file_1",
                        "name": "CopyMe.mkv",
                        "mimeType": "video/x-matroska",
                        "parents": ["dir_dst"],
                        "size": "1024",
                        "md5Checksum": "md5_cp",
                        "modifiedTime": "2026-01-01T00:00:00Z",
                        "trashed": false
                    }))
                }),
            )
            .route(
                "/drive/v3/changes",
                get(move || {
                    let cas_seq = Arc::clone(&cas_seq_c);
                    let db = db_c.clone();
                    async move {
                        let seq = cas_seq.fetch_add(1, Ordering::SeqCst) + 1;
                        let bumped = format!("tok_fb_race_{}", seq);
                        let _ = db.refresh_drive_stats_and_token("drv_fb", &bumped).await;
                        Json(serde_json::json!({
                            "newStartPageToken": format!("tok_fb_next_{}", seq),
                            "changes": [{
                                "fileId": "f_cas",
                                "removed": false,
                                "file": {
                                    "id": "f_cas",
                                    "name": "Cas.mkv",
                                    "mimeType": "video/x-matroska",
                                    "parents": ["drv_fb"],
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
            id: "acc_fb".into(),
            name: "FbAcc".into(),
            email: "fb@example.com".into(),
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
            drive_id: "drv_fb".into(),
            account_id: acc.id.clone(),
            watch_account_id: String::new(),
            pool_id: String::new(),
            pull_concurrency_mode: "auto".into(),
            pull_concurrency: 0,
            pull_stream_cap: 0,
            pull_calibrated_at: None,
            drive_name: "FbDrive".into(),
            remark: String::new(),
            is_team_drive: true,
            start_page_token: "tok_fb_1".into(),
            watch_channel_id: String::new(),
            watch_resource_id: String::new(),
            watch_expiration: None,
            total_nodes: 0,
            last_full_sync_at: None,
            last_inc_sync_at: None,
        })
        .await
        .unwrap();

        let mk_node = |id: &str, pid: &str, name: &str, is_dir: bool| CloudNode {
            id: id.into(),
            drive_id: "drv_fb".into(),
            parent_id: pid.into(),
            name: name.into(),
            mime_type: if is_dir {
                "application/vnd.google-apps.folder".into()
            } else {
                "video/x-matroska".into()
            },
            is_dir,
            size: if is_dir { 0 } else { 1024 },
            md5_checksum: String::new(),
            modified_time: 100,
            shortcut_target_id: String::new(),
            shortcut_target_mime: String::new(),
            trashed: false,
        };
        db.upsert_nodes_batch(&[
            mk_node("dir_src", "drv_fb", "Src", true),
            mk_node("dir_dst", "drv_fb", "Dst", true),
            mk_node("f_del", "dir_src", "DeleteMe.mkv", false),
            mk_node("f_mov", "dir_src", "MoveMe.mkv", false),
            mk_node("f_cpy", "dir_src", "CopyMe.mkv", false),
        ])
        .await
        .unwrap();

        let mut cfg = db.load_config().unwrap();
        cfg.rclone_targets.push(RcloneTarget {
            id: "rc_fb".into(),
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
        gdrive.seed_test_access_token(&acc.id, "tok_fb");
        let coord = SyncCoordinator::new(db.clone(), gdrive, IntegrationDispatcher::new().unwrap());

        // Tokenized drive with CAS exhaustion must leave gd_nodes untouched.
        let created = mkdir_cloud(&coord, "drv_fb", "drv_fb", "CreatedDir".into())
            .await
            .unwrap();
        assert_eq!(created.id, "new_dir_1");
        assert!(db.get_node("new_dir_1").await.unwrap().is_none());
        assert_eq!(rclone_hits.load(Ordering::SeqCst), 0);

        let del_out = delete_cloud_items(
            &coord,
            "drv_fb",
            &["f_del".into()],
            FmOpResult {
                succeeded: 0,
                failed: 0,
                messages: Vec::new(),
                errors: Vec::new(),
            },
        )
        .await
        .unwrap();
        assert_eq!(del_out.succeeded, 1);
        assert!(db.get_node("f_del").await.unwrap().is_some());
        assert_eq!(rclone_hits.load(Ordering::SeqCst), 0);

        let mv_req = FmTransferReq {
            src_medium: "gdrive".into(),
            src_drive_id: "drv_fb".into(),
            item_ids: vec!["f_mov".into()],
            dst_medium: "gdrive".into(),
            dst_drive_id: "drv_fb".into(),
            dst_folder_id: "dir_dst".into(),
            dst_path: String::new(),
            delete_source: false,
        };
        let mv_out = transfer_cloud_to_cloud(
            &coord,
            &mv_req,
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
        assert_eq!(mv_out.succeeded, 1);
        assert_eq!(
            db.get_node("f_mov").await.unwrap().unwrap().parent_id,
            "dir_src"
        );
        assert_eq!(rclone_hits.load(Ordering::SeqCst), 0);

        let cp_req = FmTransferReq {
            item_ids: vec!["f_cpy".into()],
            ..mv_req.clone()
        };
        let cp_out = transfer_cloud_to_cloud(
            &coord,
            &cp_req,
            false,
            FmOpResult {
                succeeded: 0,
                failed: 0,
                messages: Vec::new(),
                errors: Vec::new(),
            },
        )
        .await
        .unwrap();
        assert_eq!(cp_out.succeeded, 1);
        assert!(db.get_node("copied_file_1").await.unwrap().is_none());
        assert_eq!(rclone_hits.load(Ordering::SeqCst), 0);

        // Untokenized drive runs locked SQLite fallback and Rclone refresh hints.
        let mut drive = db.get_drive("drv_fb").await.unwrap().unwrap();
        drive.start_page_token = String::new();
        db.upsert_drive(&drive).await.unwrap();

        let before = rclone_hits.load(Ordering::SeqCst);
        let created_u = mkdir_cloud(&coord, "drv_fb", "drv_fb", "CreatedDir".into())
            .await
            .unwrap();
        assert_eq!(created_u.id, "new_dir_1");
        assert!(db.get_node("new_dir_1").await.unwrap().is_some());
        assert!(rclone_hits.load(Ordering::SeqCst) > before);

        let before = rclone_hits.load(Ordering::SeqCst);
        let del_out_u = delete_cloud_items(
            &coord,
            "drv_fb",
            &["f_del".into()],
            FmOpResult {
                succeeded: 0,
                failed: 0,
                messages: Vec::new(),
                errors: Vec::new(),
            },
        )
        .await
        .unwrap();
        assert_eq!(del_out_u.succeeded, 1);
        assert!(db.get_node("f_del").await.unwrap().is_none());
        assert!(rclone_hits.load(Ordering::SeqCst) > before);

        let before = rclone_hits.load(Ordering::SeqCst);
        let mv_out_u = transfer_cloud_to_cloud(
            &coord,
            &mv_req,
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
        assert_eq!(mv_out_u.succeeded, 1);
        assert_eq!(
            db.get_node("f_mov").await.unwrap().unwrap().parent_id,
            "dir_dst"
        );
        assert!(rclone_hits.load(Ordering::SeqCst) > before);

        let before = rclone_hits.load(Ordering::SeqCst);
        let cp_out_u = transfer_cloud_to_cloud(
            &coord,
            &cp_req,
            false,
            FmOpResult {
                succeeded: 0,
                failed: 0,
                messages: Vec::new(),
                errors: Vec::new(),
            },
        )
        .await
        .unwrap();
        assert_eq!(cp_out_u.succeeded, 1);
        assert!(db.get_node("copied_file_1").await.unwrap().is_some());
        assert!(rclone_hits.load(Ordering::SeqCst) > before);

        srv.abort();
        coord.shutdown_log_writer().await;
    }

    #[tokio::test]
    async fn test_mkdir_cloud_returns_ok_when_reconcile_fails_after_drive_write() {
        use crate::gdrive::GoogleDriveHub;
        use crate::integrations::IntegrationDispatcher;
        use axum::routing::{get, post};
        use chrono::Utc;

        let tmp = tempfile::TempDir::new().unwrap();
        let db = Database::open(&tmp.path().join("fm_mkdir_reconcile_err.db")).unwrap();

        let app = Router::new()
            .route(
                "/drive/v3/files",
                post(|| async {
                    Json(serde_json::json!({
                        "id": "new_dir_reconcile_err",
                        "name": "CreatedDir",
                        "mimeType": "application/vnd.google-apps.folder",
                        "parents": ["drv_mk"],
                        "modifiedTime": "2026-01-01T00:00:00Z",
                        "trashed": false
                    }))
                }),
            )
            .route(
                "/drive/v3/changes",
                get(|| async {
                    (
                        StatusCode::BAD_REQUEST,
                        Json(serde_json::json!({ "error": { "message": "changes unavailable" } })),
                    )
                }),
            );

        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let base_url = format!("http://{}", listener.local_addr().unwrap());
        let srv = tokio::spawn(async move {
            let _ = axum::serve(listener, app).await;
        });

        let acc = GoogleAccount {
            id: "acc_mk".into(),
            name: "MkAcc".into(),
            email: "mk@example.com".into(),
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
            drive_id: "drv_mk".into(),
            account_id: acc.id.clone(),
            watch_account_id: String::new(),
            pool_id: String::new(),
            pull_concurrency_mode: "auto".into(),
            pull_concurrency: 0,
            pull_stream_cap: 0,
            pull_calibrated_at: None,
            drive_name: "MkDrive".into(),
            remark: String::new(),
            is_team_drive: true,
            start_page_token: "tok_mk_1".into(),
            watch_channel_id: String::new(),
            watch_resource_id: String::new(),
            watch_expiration: None,
            total_nodes: 0,
            last_full_sync_at: None,
            last_inc_sync_at: None,
        })
        .await
        .unwrap();

        let gdrive = GoogleDriveHub::new_with_base_urls("", 1000.0, &base_url, &base_url).unwrap();
        gdrive.seed_test_access_token(&acc.id, "tok_mk");
        let coord = SyncCoordinator::new(db.clone(), gdrive, IntegrationDispatcher::new().unwrap());

        let created = mkdir_cloud(&coord, "drv_mk", "drv_mk", "CreatedDir".into())
            .await
            .expect("mkdir_cloud must succeed when Drive write committed despite reconcile error");
        assert_eq!(created.id, "new_dir_reconcile_err");
        assert_eq!(created.path, "/MkDrive/CreatedDir");
        assert!(
            db.get_node("new_dir_reconcile_err")
                .await
                .unwrap()
                .is_none(),
            "tokenized gd_nodes must remain untouched when reconcile fails"
        );
        assert!(
            coord
                .log_ring
                .lock()
                .iter()
                .any(|e| e.level == "WARN" && e.message.contains("同步追平失败")),
            "expected WARN log for non-fatal reconcile error"
        );

        srv.abort();
        coord.shutdown_log_writer().await;
    }
}
