use super::types::{ConcurrentMetaDownloadReq, PendingMetaDl, StagedItemMeta};
use crate::engine::pool::ResolvedReadPool;
use crate::engine::SyncCoordinator;
use crate::metadata_transfer::{MetaDownloadItem, MetaReadPool};
use anyhow::{anyhow, Result};
use std::collections::HashSet;
use std::path::{Path, PathBuf};

pub(super) struct DownloadConcurrencyPlan {
    pub(super) unique_count: usize,
    pub(super) dl_conc: usize,
    pub(super) mode_tag: &'static str,
    pub(super) acct_count: usize,
}

/// Computes deduplicated target count and adaptive stream concurrency for a metadata download batch.
pub(super) fn compute_download_concurrency(
    pending_meta_dls: &[PendingMetaDl],
    req: &ConcurrentMetaDownloadReq<'_>,
) -> DownloadConcurrencyPlan {
    let unique_count = pending_meta_dls
        .iter()
        .map(|i| &i.dst)
        .collect::<HashSet<_>>()
        .len();
    let all_local_mount = pending_meta_dls.iter().all(|i| i.use_local_mount);
    let read_projects = crate::gdrive::count_distinct_projects(&req.read_pool.accounts);
    let is_auto_conc = req.num_threads == 0;
    let dl_conc = SyncCoordinator::resolve_meta_download_streams(
        req.num_threads,
        req.read_pool.accounts.len(),
        read_projects,
        req.meta_download_cap,
        all_local_mount,
        unique_count,
    );
    DownloadConcurrencyPlan {
        unique_count,
        dl_conc,
        mode_tag: if is_auto_conc { "自动" } else { "手动" },
        acct_count: req.read_pool.accounts.len(),
    }
}

pub(super) fn to_pipeline_download_items(
    pending_meta_dls: Vec<PendingMetaDl>,
) -> Vec<MetaDownloadItem> {
    pending_meta_dls
        .into_iter()
        .map(|item| {
            let dst_display = item.dst.to_string_lossy().to_string();
            MetaDownloadItem {
                node: item.node,
                full_cp: item.full_cp,
                rel_path: item.rel_path,
                dst: item.dst,
                dst_display,
                local_mount_root: item.local_mount_root,
                use_local_mount: item.use_local_mount,
                is_overwrite: item.is_overwrite,
            }
        })
        .collect()
}

pub(super) fn build_meta_read_pool(read_pool: &ResolvedReadPool) -> MetaReadPool {
    MetaReadPool {
        accounts: read_pool.accounts.clone(),
        pool_key: read_pool.pool_key.clone(),
        strategy: read_pool.strategy,
        cooldown_base_secs: read_pool.cooldown_base_secs,
    }
}

pub(super) fn resolve_stage_parent(
    stage_parent: &Path,
    pending_meta_dls: &[PendingMetaDl],
) -> PathBuf {
    if !stage_parent.as_os_str().is_empty() {
        stage_parent.to_path_buf()
    } else {
        pending_meta_dls
            .first()
            .and_then(|item| item.dst.parent().map(Path::to_path_buf))
            .unwrap_or_else(std::env::temp_dir)
    }
}

/// Deduplicates pending downloads by final destination path and maps each unique item
/// onto a deterministic path within `stage_dir`.
pub(super) fn plan_staged_downloads(
    pending_meta_dls: Vec<PendingMetaDl>,
    stage_dir: &Path,
) -> (Vec<PendingMetaDl>, Vec<StagedItemMeta>) {
    let orig_len = pending_meta_dls.len();
    let mut seen_dsts: HashSet<PathBuf> = HashSet::with_capacity(orig_len);
    let mut staged_items: Vec<PendingMetaDl> = Vec::with_capacity(orig_len);
    let mut staged_meta: Vec<StagedItemMeta> = Vec::with_capacity(orig_len);
    for (orig_idx, mut item) in pending_meta_dls.into_iter().enumerate() {
        if !seen_dsts.insert(item.dst.clone()) {
            continue;
        }
        let final_dst = item.dst;
        let staged_path = stage_dir.join(format!("{:06}.stage", orig_idx));
        let rel_path = item.rel_path.clone();
        let require_existing_parent = item.require_existing_parent;
        item.dst = staged_path.clone();
        staged_items.push(item);
        staged_meta.push(StagedItemMeta {
            orig_idx,
            staged_path,
            final_dst,
            rel_path,
            require_existing_parent,
        });
    }
    (staged_items, staged_meta)
}

/// Snapshots whether each pending download's target parent directory exists while
/// `strm_dir_locks` is held so staged commits will not recreate folders deleted concurrently
/// during unlocked network transfers.
pub(in crate::engine::full_sync) async fn snapshot_pending_meta_dl_parents(
    pending_meta_dls: &mut [PendingMetaDl],
) -> Result<()> {
    if pending_meta_dls.is_empty() {
        return Ok(());
    }
    let parents: Vec<Option<PathBuf>> = pending_meta_dls
        .iter()
        .map(|item| item.dst.parent().map(Path::to_path_buf))
        .collect();
    let existing_flags = tokio::task::spawn_blocking(move || {
        let mut dir_cache: std::collections::HashMap<PathBuf, bool> =
            std::collections::HashMap::new();
        parents
            .into_iter()
            .map(|parent_opt| {
                parent_opt.is_some_and(|p| {
                    *dir_cache
                        .entry(p)
                        .or_insert_with_key(|k| crate::path_utils::to_windows_io_path(k).is_dir())
                })
            })
            .collect::<Vec<bool>>()
    })
    .await
    .map_err(|e| anyhow!("检查元数据父目录状态任务异常: {}", e))?;
    for (item, exists) in pending_meta_dls.iter_mut().zip(existing_flags) {
        item.require_existing_parent = exists;
    }
    Ok(())
}
