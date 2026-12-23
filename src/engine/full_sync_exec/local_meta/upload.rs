use super::super::super::{SyncCoordinator, MAX_SAMPLE_ACTIONS};
use super::super::state::{FullSyncRunCtx, FullSyncRunState, LocalOnlyMetaItem};
use crate::job_control::JobControl;
use crate::metadata_transfer::{MetaUploadItem, UploadPreloadBudget};
use anyhow::{anyhow, Result};
use std::collections::HashSet;
use std::sync::Arc;

pub(super) async fn resolve_and_queue_local_uploads(
    coord: &SyncCoordinator,
    ctx: &FullSyncRunCtx<'_>,
    drive_id: &str,
    upload_candidates: Vec<(LocalOnlyMetaItem, String)>,
    state: &mut FullSyncRunState,
) -> Vec<MetaUploadItem> {
    let mut pending_local_uploads = Vec::new();
    if upload_candidates.is_empty() {
        return pending_local_uploads;
    }

    let mut missing_seen: HashSet<&str> = HashSet::new();
    let mut missing_paths: Vec<String> = Vec::new();
    for (_, full_parent_cp) in &upload_candidates {
        if !state.folder_id_cache.contains_key(full_parent_cp)
            && missing_seen.insert(full_parent_cp.as_str())
        {
            missing_paths.push(full_parent_cp.clone());
        }
    }
    if !missing_paths.is_empty() {
        let drive_id_owned = drive_id.to_string();
        if let Ok(resolved) = coord
            .db
            .run_blocking(move |db| db.find_folder_ids_by_paths(&drive_id_owned, &missing_paths))
            .await
        {
            state.folder_id_cache.extend(resolved);
        }
    }

    for (item, full_parent_cp) in upload_candidates {
        let Some(Some(parent_fid)) = state.folder_id_cache.get(&full_parent_cp) else {
            continue;
        };
        if ctx.dry_run {
            state.stats.meta_uploaded += 1;
            if state.stats.sample_actions.len() < MAX_SAMPLE_ACTIONS {
                state
                    .stats
                    .sample_actions
                    .push(format!("[拟上传] {}", item.rel_path));
            }
        } else {
            let fname = item
                .local_path
                .file_name()
                .map(|n| n.to_string_lossy().to_string())
                .unwrap_or_default();
            pending_local_uploads.push(MetaUploadItem {
                drive_id: drive_id.to_string(),
                parent_id: parent_fid.clone(),
                existing_file_id: None,
                file_name: fname,
                rel_path: item.rel_path,
                src: item.local_path,
                preloaded_bytes: None,
            });
        }
    }

    pending_local_uploads
}

pub(super) async fn preload_local_upload_bytes(
    task_ctrl: &Arc<JobControl>,
    mut pending_local_uploads: Vec<MetaUploadItem>,
    state: &mut FullSyncRunState,
) -> Result<()> {
    if state.was_cancelled || pending_local_uploads.is_empty() {
        return Ok(());
    }
    // Snapshot local upload bytes while `strm_dir_locks` is still held so unlocked HTTP
    // uploads do not race with concurrent local mutations. Enforce per-file and batch
    // byte caps so large metadata files fall back to on-demand reads without OOM risk.
    let ctrl = Arc::clone(task_ctrl);
    let mut preload_budget = UploadPreloadBudget::default_caps();
    let (preloaded_uploads, cancelled) = tokio::task::spawn_blocking(move || {
        let mut cancelled = false;
        for item in &mut pending_local_uploads {
            if ctrl.is_cancelled() {
                cancelled = true;
                break;
            }
            item.preloaded_bytes = preload_budget.try_preload_file(&item.src);
        }
        (pending_local_uploads, cancelled)
    })
    .await
    .map_err(|e| anyhow!("预读本地元数据任务异常: {}", e))?;
    if cancelled {
        state.was_cancelled = true;
    } else {
        state.pending_local_meta_ups.extend(preloaded_uploads);
    }
    Ok(())
}
