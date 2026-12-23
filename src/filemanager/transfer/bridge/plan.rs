use super::load::FetchedCloudItem;
use crate::db::Database;
use crate::engine::SyncCoordinator;
use crate::filemanager::blocking::{
    check_blocking_fs_cancelled, run_blocking_fs_cancellable, BlockingFsTier,
};
use crate::filemanager::security::{
    collect_allowed_local_roots, resolve_allowed_target_path_with_roots,
};
use crate::models::CloudNode;
use crate::path_utils::sanitize_local_segment;
use crate::strm::ScopedRootValidator;
use anyhow::Result;
use std::path::{Path, PathBuf};

pub(super) struct PendingFmDownload {
    pub(super) file_id: String,
    pub(super) name: String,
    pub(super) size: i64,
    pub(super) target: PathBuf,
    pub(super) dir_idx: Option<usize>,
}

pub(super) struct DirDownloadSummary {
    pub(super) name: String,
    pub(super) succeeded: usize,
    pub(super) failed: usize,
}

pub(super) struct DownloadPlan {
    pub(super) dir_summaries: Vec<DirDownloadSummary>,
    pub(super) jobs: Vec<PendingFmDownload>,
    pub(super) plan_failed: usize,
    pub(super) plan_errors: Vec<String>,
}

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

pub(super) async fn plan_cloud_download_jobs(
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
