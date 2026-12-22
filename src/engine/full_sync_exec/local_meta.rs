use super::super::{SyncCoordinator, MAX_SAMPLE_ACTIONS};
use super::state::{
    FullSyncRules, FullSyncRunCtx, FullSyncRunState, FullSyncSnapshot, LocalOnlyMetaItem,
};
use crate::job_control::JobControl;
use crate::metadata::{
    evaluate_alive_metadata, is_stream_tech_cache, AliveMetaDecision, AliveMetaInput,
};
use crate::metadata_transfer::{MetaUploadItem, UploadPreloadBudget};
use crate::models::*;
use anyhow::{anyhow, Result};
use std::collections::HashSet;
use std::path::{Path, PathBuf};
use std::sync::Arc;

struct ClassifiedLocalOnlyMetas {
    local_metas_to_delete: Vec<(PathBuf, String)>,
    upload_candidates: Vec<(LocalOnlyMetaItem, String)>,
}

pub(super) async fn reconcile_local_only_metadata(
    coord: &SyncCoordinator,
    task: &SyncTask,
    ctx: &FullSyncRunCtx<'_>,
    snapshot: &FullSyncSnapshot,
    local_only_metas: Vec<LocalOnlyMetaItem>,
    pending_approval: &mut Option<(PendingApprovalBatch, crate::engine::CircuitBreakerReason)>,
    state: &mut FullSyncRunState,
) -> Result<()> {
    let has_drive_and_acc = snapshot.maybe_drive.is_some() && snapshot.maybe_acc.is_some();
    let classified =
        classify_local_only_metadata(task, ctx.rules, has_drive_and_acc, local_only_metas).await?;

    let pending_local_uploads =
        if let (Some(ref drive), Some(_)) = (&snapshot.maybe_drive, &snapshot.maybe_acc) {
            resolve_and_queue_local_uploads(
                coord,
                ctx,
                &drive.drive_id,
                classified.upload_candidates,
                state,
            )
            .await
        } else {
            Vec::new()
        };

    delete_or_defer_local_only_metas(
        ctx.dry_run,
        classified.local_metas_to_delete,
        pending_approval,
        state,
    )
    .await?;

    preload_local_upload_bytes(ctx.task_ctrl, pending_local_uploads, state).await
}

async fn classify_local_only_metadata(
    task: &SyncTask,
    rules: &FullSyncRules,
    has_drive_and_acc: bool,
    local_only_metas: Vec<LocalOnlyMetaItem>,
) -> Result<ClassifiedLocalOnlyMetas> {
    let existing_local_only_metas = if local_only_metas.is_empty() {
        Vec::new()
    } else {
        tokio::task::spawn_blocking(move || {
            local_only_metas
                .into_iter()
                .filter(|item| item.local_path.exists())
                .collect::<Vec<_>>()
        })
        .await
        .map_err(|e| anyhow!("检查本地多余元数据状态任务异常: {}", e))?
    };

    let mut local_metas_to_delete: Vec<(PathBuf, String)> = Vec::new();
    let mut upload_candidates: Vec<(LocalOnlyMetaItem, String)> = Vec::new();
    for item in existing_local_only_metas {
        let can_upload =
            rules.upload_exts.contains(&item.ext) && !is_stream_tech_cache(&item.rel_path);
        let dec = evaluate_alive_metadata(
            task,
            AliveMetaInput {
                cloud_exists: false,
                local_exists: true,
                same_content: false,
                cloud_mtime: 0,
                local_mtime: 0,
                cloud_explicitly_deleted_event: false,
                allowed_for_upload: can_upload,
            },
        );
        match dec {
            AliveMetaDecision::DeleteLocal => {
                local_metas_to_delete.push((item.local_path, item.rel_path));
            }
            AliveMetaDecision::UploadNewToCloud => {
                if !has_drive_and_acc {
                    continue;
                }
                let parent_rel = Path::new(&item.rel_path)
                    .parent()
                    .map(|p| p.to_string_lossy().replace('\\', "/"))
                    .unwrap_or_default();
                let full_parent_cp = if parent_rel.is_empty() {
                    item.cloud_path.clone()
                } else {
                    format!("{}/{}", item.cloud_path.trim_end_matches('/'), parent_rel)
                };
                upload_candidates.push((item, full_parent_cp));
            }
            _ => {}
        }
    }

    Ok(ClassifiedLocalOnlyMetas {
        local_metas_to_delete,
        upload_candidates,
    })
}

async fn resolve_and_queue_local_uploads(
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

async fn delete_or_defer_local_only_metas(
    dry_run: bool,
    local_metas_to_delete: Vec<(PathBuf, String)>,
    pending_approval: &mut Option<(PendingApprovalBatch, crate::engine::CircuitBreakerReason)>,
    state: &mut FullSyncRunState,
) -> Result<()> {
    if local_metas_to_delete.is_empty() {
        return Ok(());
    }
    if state.stats.circuit_breaker_triggered {
        if let Some((ref mut batch, _)) = pending_approval {
            batch.delete_meta_paths.extend(
                local_metas_to_delete
                    .into_iter()
                    .map(|(lp, _)| lp.to_string_lossy().to_string()),
            );
        }
        return Ok(());
    }

    let sample_room = MAX_SAMPLE_ACTIONS.saturating_sub(state.stats.sample_actions.len());
    let (deleted_cnt, samples) = tokio::task::spawn_blocking(move || {
        let mut cnt = 0usize;
        let mut samples = Vec::new();
        for (lp, rel_s) in local_metas_to_delete {
            if !dry_run {
                let _ = std::fs::remove_file(&lp);
            }
            cnt += 1;
            if samples.len() < sample_room {
                samples.push(format!("[-多余元数据] {}", rel_s));
            }
        }
        (cnt, samples)
    })
    .await
    .map_err(|e| anyhow!("清理多余元数据任务异常: {}", e))?;
    state.stats.meta_deleted_or_gc += deleted_cnt;
    state.stats.sample_actions.extend(samples);
    Ok(())
}

async fn preload_local_upload_bytes(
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
