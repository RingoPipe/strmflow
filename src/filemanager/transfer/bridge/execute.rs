use super::plan::{DirDownloadSummary, PendingFmDownload};
use crate::engine::SyncCoordinator;
use crate::filemanager::types::FmOpResult;
use crate::models::{DriveRecord, GoogleAccount};
use anyhow::Result;
use std::sync::Arc;
use tokio::sync::Semaphore;

pub(in crate::filemanager::transfer) fn effective_download_streams(
    base_dl_streams: usize,
    has_large: bool,
    job_count: usize,
) -> usize {
    let capped = if has_large {
        base_dl_streams.min(4)
    } else {
        base_dl_streams
    };
    capped.min(job_count).max(1)
}

pub(super) async fn execute_cloud_download_jobs(
    coord: &SyncCoordinator,
    src_drive: &DriveRecord,
    src_acc: &GoogleAccount,
    base_dl_streams: usize,
    jobs: Vec<PendingFmDownload>,
    dir_summaries: &mut [DirDownloadSummary],
    out: &mut FmOpResult,
) -> Result<()> {
    if jobs.is_empty() {
        return Ok(());
    }
    // Keep large-file batches (any file > 20 MB) gentle at <= 4 streams to avoid bandwidth saturation
    let has_large = jobs.iter().any(|j| j.size > 20 * 1024 * 1024);
    let eff_streams = effective_download_streams(base_dl_streams, has_large, jobs.len());
    let sem = Arc::new(Semaphore::new(eff_streams));
    let mut handles = Vec::with_capacity(jobs.len());
    for job in jobs {
        let permit = sem.clone().acquire_owned().await?;
        let coord_c = coord.clone();
        let drv_c = src_drive.clone();
        let acc_c = src_acc.clone();
        let dir_idx = job.dir_idx;
        let handle = tokio::spawn(async move {
            let _permit = permit;
            match coord_c
                .download_cloud_file_to_path(&drv_c, &acc_c, &job.file_id, &job.target)
                .await
            {
                Ok(_) => Ok((job.name, job.dir_idx)),
                Err(e) => Err((job.name, job.dir_idx, e.to_string())),
            }
        });
        handles.push((dir_idx, handle));
    }
    for (dir_idx, h) in handles {
        match h.await {
            Ok(Ok((name, Some(d_idx)))) => {
                if let Some(entry) = dir_summaries.get_mut(d_idx) {
                    entry.succeeded += 1;
                }
                let _ = name;
            }
            Ok(Ok((name, None))) => {
                out.succeeded += 1;
                out.messages.push(format!("已下载 {}", name));
            }
            Ok(Err((name, Some(d_idx), err))) => {
                if let Some(entry) = dir_summaries.get_mut(d_idx) {
                    entry.failed += 1;
                }
                out.failed += 1;
                out.errors.push(format!("下载 '{}' 失败: {}", name, err));
            }
            Ok(Err((name, None, err))) => {
                out.failed += 1;
                out.errors.push(format!("下载 '{}' 失败: {}", name, err));
            }
            Err(e) => {
                if let Some(d_idx) = dir_idx {
                    if let Some(entry) = dir_summaries.get_mut(d_idx) {
                        entry.failed += 1;
                    }
                }
                out.failed += 1;
                out.errors.push(format!("下载任务异常: {}", e));
            }
        }
    }
    Ok(())
}
