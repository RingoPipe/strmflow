use super::super::security::{
    collect_allowed_local_roots, resolve_allowed_existing_mutation_path_with_roots,
};
use super::super::types::{FmOpResult, FmTransferReq};
use super::super::{
    notify_rclone_paths, resolve_cloud_folder_in_drive, resolve_drive_writable_pool_or_err,
};
use crate::engine::SyncCoordinator;
use crate::integrations::RcloneRefreshHint;
use crate::models::{CloudNode, GoogleAccount, PoolScheduleStrategy};
use anyhow::{anyhow, Result};
use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::Arc;
use tokio::sync::Semaphore;

struct CloudWritePool {
    accts: Vec<GoogleAccount>,
    pkey: String,
    strat: PoolScheduleStrategy,
    cd: u64,
}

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
        .upload_file_resumable_pooled(
            &target.accts,
            &target.pkey,
            target.strat,
            target.cd,
            &target.dst_drive_id,
            &target.dst_fid,
            None,
            &job.fname,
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
    tokio::task::spawn_blocking(move || -> Result<_> {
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
    })
    .await
    .map_err(|e| anyhow!("上传路径校验任务异常: {}", e))?
}

async fn execute_local_upload_jobs(
    coord: &SyncCoordinator,
    pool: CloudWritePool,
    dst_drive_id: &str,
    dst_fid: &str,
    is_move: bool,
    upload_jobs: Vec<LocalUploadJob>,
    out: &mut FmOpResult,
) -> Result<Vec<RcloneRefreshHint>> {
    let mut hints = Vec::new();
    if upload_jobs.is_empty() {
        return Ok(hints);
    }
    let eff_streams = crate::gdrive::auto_cloud_write_streams(pool.accts.len(), 0)
        .min(upload_jobs.len())
        .max(1);
    let sem = Arc::new(Semaphore::new(eff_streams));
    let target = Arc::new(LocalUploadTarget {
        accts: pool.accts,
        pkey: pool.pkey,
        strat: pool.strat,
        cd: pool.cd,
        dst_drive_id: dst_drive_id.to_string(),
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

    for (src, fname, _) in &uploaded_items {
        if is_move {
            let _ = tokio::fs::remove_file(src).await;
        }
        out.succeeded += 1;
        out.messages.push(format!("已上传 {}", fname));
    }

    match coord
        .reconcile_drive_after_cloud_mutation(
            dst_drive_id,
            "FileManagerUpload",
            uploaded_items.len(),
        )
        .await
    {
        Ok(true) => {}
        Ok(false) => {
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
                }
                Err(e) => {
                    out.errors.push(format!("更新本地目录树失败: {}", e));
                }
            }
        }
        Err(e) => {
            out.errors.push(format!("上传后同步追平失败: {}", e));
        }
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
    let (w_accts, w_pkey, w_strat, w_cd) =
        resolve_drive_writable_pool_or_err(coord, &dst_drive, &dst_acc, false, "上传文件").await?;

    let (upload_jobs, plan_failed, plan_errors) =
        plan_local_upload_jobs(coord, &req.item_ids).await?;
    out.failed += plan_failed;
    out.errors.extend(plan_errors);

    let pool = CloudWritePool {
        accts: w_accts,
        pkey: w_pkey,
        strat: w_strat,
        cd: w_cd,
    };
    let hints = execute_local_upload_jobs(
        coord,
        pool,
        &dst_drive.drive_id,
        &dst_fid,
        is_move,
        upload_jobs,
        &mut out,
    )
    .await?;

    notify_rclone_paths(coord, hints).await;
    Ok(out)
}
