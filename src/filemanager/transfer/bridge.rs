use super::super::blocking::{
    check_blocking_fs_cancelled, run_blocking_fs_cancellable, BlockingFsTier,
};
use super::super::security::{collect_allowed_local_roots, resolve_allowed_target_path_with_roots};
use super::super::types::{FmOpResult, FmTransferReq};
use super::super::{ensure_cloud_node_belongs_to_drive, validate_cloud_id};
pub(super) use super::bridge_upload::transfer_local_to_cloud;
use crate::db::Database;
use crate::engine::SyncCoordinator;
use crate::models::{CloudNode, DriveRecord, GoogleAccount};
use crate::path_utils::sanitize_local_segment;
use crate::strm::ScopedRootValidator;
use anyhow::{anyhow, Result};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use tokio::sync::Semaphore;

struct PendingFmDownload {
    file_id: String,
    name: String,
    size: i64,
    target: PathBuf,
    dir_idx: Option<usize>,
}

struct DirDownloadSummary {
    name: String,
    succeeded: usize,
    failed: usize,
}

struct DownloadPlan {
    dir_summaries: Vec<DirDownloadSummary>,
    jobs: Vec<PendingFmDownload>,
    plan_failed: usize,
    plan_errors: Vec<String>,
}

type FetchedCloudItem = (CloudNode, Vec<(CloudNode, String)>);

fn resolve_safe_download_target(
    validator: &mut ScopedRootValidator,
    rel: &str,
    label: &str,
    node_id: &str,
    plan: &mut DownloadPlan,
) -> Option<PathBuf> {
    match validator.safe_join(rel) {
        Ok(p) => Some(p),
        Err(e) => {
            tracing::warn!(
                node_id = %node_id,
                rel = %rel,
                error = %e,
                "Skipping unsafe path during transfer_items"
            );
            plan.plan_failed += 1;
            plan.plan_errors
                .push(format!("跳过不安全{}路径 '{}': {}", label, rel, e));
            None
        }
    }
}

async fn load_cloud_download_items(
    coord: &SyncCoordinator,
    src_drive_id: &str,
    item_ids: &[String],
) -> Result<(DriveRecord, GoogleAccount, Vec<FetchedCloudItem>, usize)> {
    let src_drive_id_q = src_drive_id.trim().to_string();
    let item_ids_q = item_ids.to_vec();
    coord
        .db
        .run_blocking(move |db| {
            let src_drive = db
                .get_drive(&src_drive_id_q)?
                .ok_or_else(|| anyhow!("源网盘不存在"))?;
            let src_acc = db
                .get_account(&src_drive.account_id)?
                .ok_or_else(|| anyhow!("未找到源网盘账号"))?;
            let mut fetched = Vec::with_capacity(item_ids_q.len());
            let mut missing = 0usize;
            for id in &item_ids_q {
                let clean_id = validate_cloud_id(id, "云端节点 ID")?;
                let Some(node) = db.get_node(&clean_id)? else {
                    missing += 1;
                    continue;
                };
                ensure_cloud_node_belongs_to_drive(&node, &src_drive.drive_id)?;
                let sub = if node.is_dir {
                    db.list_subtree_files_with_rel_path(&src_drive.drive_id, &node.id)?
                } else {
                    Vec::new()
                };
                fetched.push((node, sub));
            }
            Ok((src_drive, src_acc, fetched, missing))
        })
        .await
}

fn plan_folder_download_jobs(
    dst_validator: &mut ScopedRootValidator,
    data_dir: Option<&Path>,
    node: CloudNode,
    sub: Vec<(CloudNode, String)>,
    allowed_roots: &[PathBuf],
    plan: &mut DownloadPlan,
) -> Result<()> {
    let drive_folder_seg = Database::sanitize_drive_segment(&node.name);
    let folder_seg = sanitize_local_segment(&drive_folder_seg);
    let Some(folder_dst) =
        resolve_safe_download_target(dst_validator, &folder_seg, "目录", &node.id, plan)
    else {
        return Ok(());
    };
    crate::path_utils::create_dir_all_inheriting_perms(&folder_dst)?;
    let mut folder_validator = ScopedRootValidator::with_guards(
        &folder_dst,
        Some(allowed_roots.to_vec()),
        data_dir.map(Path::to_path_buf),
    )?;
    let d_idx = plan.dir_summaries.len();
    plan.dir_summaries.push(DirDownloadSummary {
        name: node.name.clone(),
        succeeded: 0,
        failed: 0,
    });
    let mut added = 0usize;
    for (child, rel) in sub {
        if child.is_dir {
            continue;
        }
        if added >= 200 {
            plan.plan_errors
                .push("单次目录下载上限 200 个文件，已截断".into());
            break;
        }
        let Some(target) =
            resolve_safe_download_target(&mut folder_validator, &rel, "文件", &child.id, plan)
        else {
            if let Some(summary) = plan.dir_summaries.get_mut(d_idx) {
                summary.failed += 1;
            }
            continue;
        };
        if let Some(p) = target.parent() {
            let _ = crate::path_utils::create_dir_all_inheriting_perms(p);
        }
        plan.jobs.push(PendingFmDownload {
            file_id: child.id,
            name: child.name,
            size: child.size,
            target,
            dir_idx: Some(d_idx),
        });
        added += 1;
    }
    Ok(())
}

async fn plan_cloud_download_jobs(
    coord: &SyncCoordinator,
    dst_path_raw: String,
    fetched_items: Vec<FetchedCloudItem>,
    missing_count: usize,
) -> Result<DownloadPlan> {
    let allowed_roots = collect_allowed_local_roots(coord).await?;
    let coord_plan = coord.clone();
    run_blocking_fs_cancellable(
        coord,
        BlockingFsTier::Bulk,
        "下载目标准备",
        move |cancel| -> Result<DownloadPlan> {
            check_blocking_fs_cancelled(&cancel, "下载目标准备")?;
            let dst_dir = resolve_allowed_target_path_with_roots(
                &coord_plan,
                dst_path_raw.trim(),
                &allowed_roots,
            )?;
            crate::path_utils::create_dir_all_inheriting_perms(&dst_dir)?;
            let data_dir = coord_plan.db.data_dir().map(Path::to_path_buf);
            let mut dst_validator = ScopedRootValidator::with_guards(
                &dst_dir,
                Some(allowed_roots.clone()),
                data_dir.clone(),
            )?;

            let mut plan = DownloadPlan {
                dir_summaries: Vec::new(),
                jobs: Vec::new(),
                plan_failed: missing_count,
                plan_errors: Vec::new(),
            };

            for (node, sub) in fetched_items {
                check_blocking_fs_cancelled(&cancel, "下载目标准备")?;
                if node.is_dir {
                    plan_folder_download_jobs(
                        &mut dst_validator,
                        data_dir.as_deref(),
                        node,
                        sub,
                        &allowed_roots,
                        &mut plan,
                    )?;
                    continue;
                }
                let drive_file_seg = Database::sanitize_drive_segment(&node.name);
                let file_seg = sanitize_local_segment(&drive_file_seg);
                let Some(target) = resolve_safe_download_target(
                    &mut dst_validator,
                    &file_seg,
                    "文件",
                    &node.id,
                    &mut plan,
                ) else {
                    continue;
                };
                plan.jobs.push(PendingFmDownload {
                    file_id: node.id,
                    name: node.name,
                    size: node.size,
                    target,
                    dir_idx: None,
                });
            }
            Ok(plan)
        },
    )
    .await
}

pub(super) fn effective_download_streams(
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

async fn execute_cloud_download_jobs(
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

pub(super) async fn transfer_cloud_to_local(
    coord: &SyncCoordinator,
    req: &FmTransferReq,
    mut out: FmOpResult,
) -> Result<FmOpResult> {
    let (src_drive, src_acc, fetched_items, missing_count) =
        load_cloud_download_items(coord, &req.src_drive_id, &req.item_ids).await?;
    let (read_accts, _, _, _, _) = coord.resolve_drive_read_pool(&src_drive, &src_acc).await;
    let read_n = read_accts.len().max(1);
    let read_p = crate::gdrive::count_distinct_projects(&read_accts);
    let base_dl_streams = crate::gdrive::auto_meta_download_streams(read_n, read_p, 0);

    let mut plan =
        plan_cloud_download_jobs(coord, req.dst_path.clone(), fetched_items, missing_count).await?;
    out.failed += plan.plan_failed;
    out.errors.extend(plan.plan_errors);

    execute_cloud_download_jobs(
        coord,
        &src_drive,
        &src_acc,
        base_dl_streams,
        plan.jobs,
        &mut plan.dir_summaries,
        &mut out,
    )
    .await?;

    for summary in plan.dir_summaries {
        if summary.failed == 0 {
            out.succeeded += 1;
            out.messages.push(format!(
                "已下载目录 {} ({} 文件)",
                summary.name, summary.succeeded
            ));
        }
    }
    Ok(out)
}
