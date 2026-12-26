use super::super::super::types::FmOpResult;
use super::super::super::CloudWritePool;
use super::plan::LocalUploadJob;
use super::reconcile::reconcile_uploaded_items;
use crate::engine::SyncCoordinator;
use crate::integrations::RcloneRefreshHint;
use crate::models::{CloudNode, GoogleAccount, PoolScheduleStrategy};
use anyhow::Result;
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

pub(super) async fn execute_local_upload_jobs(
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
            if let Err(e) = tokio::fs::remove_file(crate::path_utils::to_windows_io_path(src)).await
            {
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
