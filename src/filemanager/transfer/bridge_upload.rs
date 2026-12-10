use super::super::security::{
    collect_allowed_local_roots, resolve_allowed_existing_path_with_roots,
};
use super::super::types::{FmOpResult, FmTransferReq};
use super::super::{
    notify_rclone_paths, resolve_cloud_folder_in_drive, resolve_drive_writable_pool_or_err,
};
use crate::engine::SyncCoordinator;
use crate::integrations::RcloneRefreshHint;
use crate::models::{GoogleAccount, PoolScheduleStrategy};
use anyhow::{anyhow, Result};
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
    is_move: bool,
}

async fn upload_one_local_file(
    coord: SyncCoordinator,
    target: Arc<LocalUploadTarget>,
    src: PathBuf,
    fname: String,
) -> std::result::Result<(String, Option<String>), String> {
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
            &fname,
            &src,
        )
        .await
        .map_err(|e| format!("上传 '{}' 失败: {}", fname, e))?;

    let np = coord
        .db
        .run_blocking_write(move |db| {
            let _ = db.record_self_upload(&uploaded.id, &uploaded.md5_checksum);
            let _ = db.upsert_node(&uploaded);
            Ok(db.resolve_node_path(&uploaded.id).ok().flatten())
        })
        .await
        .ok()
        .flatten();
    if target.is_move {
        let _ = tokio::fs::remove_file(&src).await;
    }
    Ok((fname, np))
}

async fn plan_local_upload_jobs(
    coord: &SyncCoordinator,
    item_ids: &[String],
) -> Result<(Vec<(PathBuf, String)>, usize, Vec<String>)> {
    let allowed_roots = collect_allowed_local_roots(coord).await?;
    let coord_plan = coord.clone();
    let item_ids = item_ids.to_vec();
    tokio::task::spawn_blocking(move || -> Result<_> {
        let mut upload_jobs: Vec<(PathBuf, String)> = Vec::new();
        let mut plan_failed = 0usize;
        let mut plan_errors: Vec<String> = Vec::new();
        for raw in &item_ids {
            let src =
                resolve_allowed_existing_path_with_roots(&coord_plan, raw.trim(), &allowed_roots)?;
            if src.is_dir() {
                plan_failed += 1;
                plan_errors.push(format!(
                    "暂仅支持上传单个或多个文件（跳过目录 '{}'）",
                    src.display()
                ));
                continue;
            }
            let fname = src
                .file_name()
                .map(|n| n.to_string_lossy().to_string())
                .unwrap_or_else(|| "file".into());
            upload_jobs.push((src, fname));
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
    upload_jobs: Vec<(PathBuf, String)>,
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
        is_move,
    });
    let mut handles = Vec::with_capacity(upload_jobs.len());
    for (src, fname) in upload_jobs {
        let permit = sem.clone().acquire_owned().await?;
        let coord_c = coord.clone();
        let target_c = Arc::clone(&target);
        handles.push(tokio::spawn(async move {
            let _permit = permit;
            upload_one_local_file(coord_c, target_c, src, fname).await
        }));
    }
    for h in handles {
        match h.await {
            Ok(Ok((fname, np))) => {
                if let Some(p) = np {
                    hints.push(RcloneRefreshHint {
                        path: p,
                        is_dir: false,
                        is_deleted: false,
                    });
                }
                out.succeeded += 1;
                out.messages.push(format!("已上传 {}", fname));
            }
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

    let _ = coord.db.refresh_drive_node_count(&dst_drive.drive_id).await;
    notify_rclone_paths(coord, hints).await;
    Ok(out)
}
