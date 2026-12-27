use super::meta_transfer::{PendingMetaDl, StagedMetaDownloadReq};
use crate::engine::pool::ResolvedReadPool;
use crate::engine::{ActiveJobGuard, SyncCoordinator, MAX_SAMPLE_ACTIONS};
use crate::metadata_transfer::CancelOnDrop;
use crate::models::{
    format_oversized_meta_reason, CloudNode, PendingApprovalBatch, PendingOversizedMetaItem,
    PoolScheduleStrategy, SyncExecutionStats, SyncTask,
};
use anyhow::{anyhow, bail, Result};
use std::collections::HashSet;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::Instant;

pub(super) fn validate_oversized_meta_selected_keys(
    selected_keys: Option<&[String]>,
) -> Result<()> {
    if let Some(keys) = selected_keys {
        if keys.is_empty() {
            bail!("请至少选择 1 个要放行的超大元数据文件");
        }
    }
    Ok(())
}

pub(super) async fn execute_oversized_meta_approval_batch(
    coord: &SyncCoordinator,
    batch: PendingApprovalBatch,
    selected_keys: Option<Vec<String>>,
    t0: Instant,
) -> Result<SyncExecutionStats> {
    let job_guard = coord.begin_job(
        "approval_execute",
        &batch.task_id,
        &batch.task_name,
        "放行拉取超大元数据",
        "正在准备流式下载...",
    );
    execute_oversized_meta_approval_batch_with_job(coord, batch, selected_keys, t0, job_guard).await
}

fn partition_oversized_meta_items(
    items: Vec<PendingOversizedMetaItem>,
    selected_keys: Option<Vec<String>>,
) -> (Vec<PendingOversizedMetaItem>, Vec<(String, i64)>) {
    let selected_set: Option<HashSet<String>> =
        selected_keys.map(|keys| keys.into_iter().collect());
    let mut to_download = Vec::new();
    let mut to_ignore = Vec::new();
    for item in items {
        let picked = match &selected_set {
            Some(set) => set.contains(&item.item_key),
            None => true,
        };
        if picked {
            to_download.push(item);
        } else {
            to_ignore.push((item.item_key, item.file_size));
        }
    }
    (to_download, to_ignore)
}

fn build_oversized_meta_downloads(
    task: &SyncTask,
    task_strm_roots: &[PathBuf],
    base_strm_root: &Path,
    to_download: Vec<PendingOversizedMetaItem>,
    stats: &mut SyncExecutionStats,
) -> (
    Vec<PendingMetaDl>,
    Vec<PendingOversizedMetaItem>,
    Vec<PendingOversizedMetaItem>,
) {
    let mut pending_dls = Vec::with_capacity(to_download.len());
    let mut dl_items = Vec::with_capacity(to_download.len());
    let mut failed_items = Vec::new();
    for item in to_download {
        let dst_path = PathBuf::from(&item.dst_path);
        let has_parent_traversal = dst_path
            .components()
            .any(|c| matches!(c, std::path::Component::ParentDir));
        let within_root = !has_parent_traversal
            && (task_strm_roots
                .iter()
                .any(|r| crate::path_utils::path_strictly_within(&dst_path, r))
                || crate::path_utils::path_strictly_within(&dst_path, base_strm_root));
        if !within_root {
            stats.errors.push(format!(
                "{}: 目标路径超出任务输出目录，已拒绝下载",
                item.rel_path
            ));
            failed_items.push(item);
            continue;
        }
        let file_name = Path::new(&item.rel_path).file_name().map_or_else(
            || item.rel_path.clone(),
            |n| n.to_string_lossy().to_string(),
        );
        pending_dls.push(PendingMetaDl {
            node: CloudNode {
                id: item.file_id.clone(),
                drive_id: if item.drive_id.is_empty() {
                    task.drive_id.clone()
                } else {
                    item.drive_id.clone()
                },
                parent_id: String::new(),
                name: file_name,
                mime_type: String::new(),
                is_dir: false,
                size: item.file_size,
                md5_checksum: String::new(),
                modified_time: 0,
                shortcut_target_id: String::new(),
                shortcut_target_mime: String::new(),
                trashed: false,
            },
            full_cp: item.full_cloud_path.clone(),
            rel_path: item.rel_path.clone(),
            dst: dst_path,
            local_mount_root: item.local_mount_root.clone(),
            use_local_mount: item.use_local_mount,
            is_overwrite: false,
            require_existing_parent: false,
        });
        dl_items.push(item);
    }
    (pending_dls, dl_items, failed_items)
}

async fn resolve_oversized_meta_read_pool(
    coord: &SyncCoordinator,
    task: &SyncTask,
    needs_drive_api: bool,
) -> Result<ResolvedReadPool> {
    if !needs_drive_api {
        return Ok(ResolvedReadPool {
            accounts: Arc::new(Vec::new()),
            pool_key: String::new(),
            strategy: PoolScheduleStrategy::RoundRobin,
            cooldown_base_secs: 60,
        });
    }
    let drive = coord
        .db
        .get_drive(&task.drive_id)
        .await?
        .ok_or_else(|| anyhow!("关联网盘 '{}' 不存在", task.drive_id))?;
    let acc = coord
        .db
        .get_account(&drive.account_id)
        .await?
        .ok_or_else(|| anyhow!("关联 Google 账号 '{}' 不存在", drive.account_id))?;
    Ok(coord.resolve_drive_read_pool_cached(&drive, &acc).await)
}

async fn finalize_oversized_meta_approval(
    coord: &SyncCoordinator,
    task: &SyncTask,
    batch: PendingApprovalBatch,
    to_ignore: Vec<(String, i64)>,
    failed_items: Vec<PendingOversizedMetaItem>,
    mut stats: SyncExecutionStats,
    t0: Instant,
) -> Result<SyncExecutionStats> {
    if !to_ignore.is_empty() {
        coord
            .db
            .record_ignored_oversized_meta(&batch.task_id, to_ignore.clone())
            .await?;
        stats.meta_oversize_skipped = to_ignore.len();
    }
    if failed_items.is_empty() {
        let _ = coord.db.take_pending_approval(&batch.id).await?;
    } else {
        let total_bytes: i64 = failed_items
            .iter()
            .fold(0i64, |acc, i| acc.saturating_add(i.file_size.max(0)));
        let limit_mb = failed_items
            .first()
            .map_or(task.max_meta_size_mb, |i| i.limit_mb);
        let pruned_batch = PendingApprovalBatch {
            id: batch.id.clone(),
            kind: batch.kind,
            task_id: batch.task_id.clone(),
            task_name: batch.task_name.clone(),
            created_at: batch.created_at,
            reason: format_oversized_meta_reason(failed_items.len(), total_bytes, limit_mb),
            breaker_meta: batch.breaker_meta,
            delete_strm_paths: batch.delete_strm_paths,
            delete_folder_paths: batch.delete_folder_paths,
            delete_meta_paths: batch.delete_meta_paths,
            oversized_meta_items: failed_items,
            media_migration_items: Vec::new(),
        };
        coord.db.replace_pending_approval(&pruned_batch).await?;
    }
    stats.duration_ms = t0.elapsed().as_millis();
    coord.db.append_history(&stats).await?;
    crate::metrics::record_oversized_meta_action("approved");
    tracing::info!(
        task_id = %batch.task_id,
        batch_id = %batch.id,
        downloaded = stats.meta_downloaded,
        ignored = to_ignore.len(),
        errors = stats.errors.len(),
        "Executed oversized metadata approval batch"
    );
    coord.emit_log(
        if stats.errors.is_empty() {
            "SUCCESS"
        } else {
            "WARN"
        },
        "OversizedMetaGuard",
        format!(
            "已处理任务 '{}' 的超大元数据待办：流式拉取 {} 个，忽略 {} 个",
            batch.task_name,
            stats.meta_downloaded,
            to_ignore.len()
        ),
    );
    Ok(stats)
}

pub(super) async fn execute_oversized_meta_approval_batch_with_job(
    coord: &SyncCoordinator,
    mut batch: PendingApprovalBatch,
    selected_keys: Option<Vec<String>>,
    t0: Instant,
    job_guard: ActiveJobGuard,
) -> Result<SyncExecutionStats> {
    validate_oversized_meta_selected_keys(selected_keys.as_deref())?;
    let task = coord
        .db
        .get_task(&batch.task_id)
        .await?
        .ok_or_else(|| anyhow!("关联同步任务 '{}' 不存在", batch.task_id))?;
    let job_id = job_guard.id().to_string();
    let job_ctrl = job_guard.control();

    let (to_download, to_ignore) = partition_oversized_meta_items(
        std::mem::take(&mut batch.oversized_meta_items),
        selected_keys,
    );

    let mut stats = SyncExecutionStats {
        task_id: batch.task_id.clone(),
        task_name: batch.task_name.clone(),
        mode: "oversized_meta_approved".into(),
        ..Default::default()
    };

    let task_strm_roots = SyncCoordinator::collect_task_strm_roots(&task);
    let base_strm_root = PathBuf::from(&task.strm_output_dir);
    let (pending_dls, dl_items, mut failed_items) = build_oversized_meta_downloads(
        &task,
        &task_strm_roots,
        &base_strm_root,
        to_download,
        &mut stats,
    );

    if !pending_dls.is_empty() {
        let needs_drive_api = pending_dls.iter().any(|d| !d.use_local_mount);
        let read_pool = resolve_oversized_meta_read_pool(coord, &task, needs_drive_api).await?;
        let lock_roots = if task_strm_roots.is_empty() {
            None
        } else {
            Some(task_strm_roots.as_slice())
        };
        let dl_outcome = {
            let dl_fut = coord.run_staged_meta_downloads(
                pending_dls,
                StagedMetaDownloadReq {
                    stage_parent: &base_strm_root,
                    lock_roots,
                    drive_id: &task.drive_id,
                    drive: None,
                    read_pool: &read_pool,
                    num_threads: task.num_threads,
                    meta_download_cap: task.meta_download_cap,
                    job_id: Some(&job_id),
                    task_ctrl: Some(&job_ctrl),
                },
            );
            // Declare cancel_guard after dl_fut so dropping this future cancels
            // job_ctrl before dl_fut's StageDirGuard::drop runs.
            let mut cancel_guard = CancelOnDrop::new(Arc::clone(&job_ctrl));
            let outcome = dl_fut.await;
            cancel_guard.disarm();
            outcome
        };
        if dl_outcome.was_cancelled {
            bail!("任务已取消");
        }
        stats.meta_downloaded = dl_outcome.downloaded;
        stats.errors.extend(dl_outcome.errors);
        for (idx, item) in dl_items.into_iter().enumerate() {
            let succeeded = dl_outcome.events.get(idx).is_some_and(Option::is_some);
            if succeeded {
                if stats.sample_actions.len() < MAX_SAMPLE_ACTIONS {
                    stats
                        .sample_actions
                        .push(format!("[放行超大元数据] {}", item.rel_path));
                }
            } else {
                failed_items.push(item);
            }
        }
    }

    finalize_oversized_meta_approval(coord, &task, batch, to_ignore, failed_items, stats, t0).await
}

#[cfg(test)]
mod tests {
    use super::*;

    fn make_item(
        key: &str,
        drive_id: &str,
        rel_path: &str,
        dst_path: &Path,
    ) -> PendingOversizedMetaItem {
        PendingOversizedMetaItem {
            item_key: key.to_string(),
            file_id: format!("fid-{key}"),
            drive_id: drive_id.to_string(),
            rel_path: rel_path.to_string(),
            full_cloud_path: format!("/Drive/{rel_path}"),
            dst_path: dst_path.to_string_lossy().to_string(),
            file_size: 25 * 1024 * 1024,
            limit_mb: 10,
            use_local_mount: false,
            local_mount_root: String::new(),
        }
    }

    #[test]
    fn validate_oversized_meta_selected_keys_rejects_only_empty_slice() {
        assert!(validate_oversized_meta_selected_keys(None).is_ok());
        assert!(validate_oversized_meta_selected_keys(Some(&[])).is_err());
        assert!(validate_oversized_meta_selected_keys(Some(&["k1".to_string()])).is_ok());
    }

    #[test]
    fn partition_oversized_meta_items_splits_selected_and_ignored() {
        let items = vec![
            make_item("k1", "d1", "a.nfo", Path::new("/strm/a.nfo")),
            make_item("k2", "d1", "b.nfo", Path::new("/strm/b.nfo")),
        ];
        let (dl_all, ignore_all) = partition_oversized_meta_items(items.clone(), None);
        assert_eq!(dl_all.len(), 2);
        assert!(ignore_all.is_empty());

        let (dl_sel, ignore_sel) =
            partition_oversized_meta_items(items, Some(vec!["k2".to_string()]));
        assert_eq!(dl_sel.len(), 1);
        assert_eq!(dl_sel[0].item_key, "k2");
        assert_eq!(ignore_sel, vec![("k1".to_string(), 25 * 1024 * 1024)]);
    }

    #[test]
    fn build_oversized_meta_downloads_enforces_root_confinement_and_drive_fallback() {
        let task = SyncTask {
            drive_id: "task-drive".to_string(),
            ..Default::default()
        };
        let base_root = PathBuf::from("/media/strm");
        let roots = vec![base_root.clone()];

        let inside = make_item(
            "ok",
            "",
            "Show/poster.jpg",
            &base_root.join("Show/poster.jpg"),
        );
        let outside = make_item("bad", "d2", "escape.jpg", Path::new("/other/escape.jpg"));
        let traversal = make_item(
            "trav",
            "d2",
            "../escape.jpg",
            Path::new("/media/strm/../escape.jpg"),
        );

        let mut stats = SyncExecutionStats::default();
        let (pending_dls, dl_items, failed_items) = build_oversized_meta_downloads(
            &task,
            &roots,
            &base_root,
            vec![inside, outside, traversal],
            &mut stats,
        );

        assert_eq!(pending_dls.len(), 1);
        assert_eq!(pending_dls[0].node.drive_id, "task-drive");
        assert_eq!(pending_dls[0].node.name, "poster.jpg");
        assert_eq!(dl_items.len(), 1);
        assert_eq!(failed_items.len(), 2);
        assert_eq!(failed_items[0].item_key, "bad");
        assert_eq!(failed_items[1].item_key, "trav");
        assert_eq!(stats.errors.len(), 2);
        assert!(stats.errors[0].contains("目标路径超出任务输出目录"));
        assert!(stats.errors[1].contains("目标路径超出任务输出目录"));
    }
}
