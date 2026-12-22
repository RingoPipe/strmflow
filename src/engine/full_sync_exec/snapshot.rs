use super::super::locks::lock_mutex_cancellable;
use super::super::overlay::StagedTreeOverlay;
use super::super::SyncCoordinator;
use super::state::{
    FullSyncRules, FullSyncRunCtx, FullSyncRunState, FullSyncSnapshot, PreloadedSubtree,
    RebuiltExpectedSets,
};
use crate::db::BlockingReadDb;
use crate::job_control::JobControl;
use crate::models::*;
use crate::path_utils::PathLookupSet;
use crate::strm::{
    file_ext_lower, is_bdmv_or_dvd_fragment, is_excluded_by_keywords, ScopedRootValidator,
};
use anyhow::{anyhow, bail, Result};
use std::collections::HashMap;
use std::path::Path;
use std::sync::Arc;

pub(super) async fn load_full_sync_snapshot(
    coord: &SyncCoordinator,
    task: &SyncTask,
    mode: SyncTriggerMode,
    mappings: &[TaskFolderMapping],
    drive_lock_held: bool,
    window_overlay: Option<(&str, &StagedTreeOverlay)>,
    task_ctrl: &Arc<JobControl>,
) -> Result<FullSyncSnapshot> {
    let snap_lock = if !task.drive_id.is_empty() && !drive_lock_held {
        Some(coord.lock_for_drive(&task.drive_id))
    } else {
        None
    };
    let _snap_guard = match snap_lock.as_deref() {
        Some(lock) => Some(lock_mutex_cancellable(lock, Some(task_ctrl)).await?),
        None => None,
    };
    let did = task.drive_id.clone();
    let is_full_local = mode == SyncTriggerMode::FullLocal;
    let mappings_for_snap = mappings.to_vec();
    let window_overlay_owned = window_overlay.map(|(tok, ov)| (tok.to_string(), ov.clone()));
    coord
        .db
        .run_blocking(move |db| {
            load_full_sync_snapshot_blocking(
                &db,
                &did,
                is_full_local,
                &mappings_for_snap,
                window_overlay_owned.as_ref(),
            )
        })
        .await
}

fn load_full_sync_snapshot_blocking(
    db: &BlockingReadDb,
    did: &str,
    is_full_local: bool,
    mappings: &[TaskFolderMapping],
    window_overlay: Option<&(String, StagedTreeOverlay)>,
) -> Result<FullSyncSnapshot> {
    let maybe_drive = if !did.is_empty() {
        db.get_drive(did)?
    } else {
        None
    };
    let maybe_acc = if let Some(ref d) = maybe_drive {
        db.get_account(&d.account_id)?
    } else {
        None
    };
    let mut snapshot_start_page_token = None;
    let mut preloaded_subtrees: Vec<Option<PreloadedSubtree>> = Vec::with_capacity(mappings.len());
    if !is_full_local {
        let drive = maybe_drive
            .as_ref()
            .ok_or_else(|| anyhow!("该任务未绑定 Google 网盘"))?;
        let _acc = maybe_acc
            .as_ref()
            .ok_or_else(|| anyhow!("该网盘绑定的 Google 账号不存在"))?;
        if drive.total_nodes == 0 {
            bail!(
                "网盘 '{}' 本地尚未建立目录树，请先执行全量拉取目录树",
                drive.drive_name
            );
        }
        snapshot_start_page_token = Some(drive.start_page_token.clone());
        let active_overlay = window_overlay.and_then(|(exp_tok, ov)| {
            if drive.start_page_token == *exp_tok {
                Some(ov)
            } else {
                None
            }
        });
        for m in mappings {
            let root_folder_id = resolve_mapping_root_folder_id(db, drive, m, active_overlay)?;
            let items = if let Some(ov) = active_overlay {
                ov.list_subtree_files_with_rel_path(db, &drive.drive_id, &root_folder_id)?
            } else {
                db.list_subtree_files_with_rel_path(&drive.drive_id, &root_folder_id)?
            };
            preloaded_subtrees.push(Some(PreloadedSubtree {
                root_folder_id,
                items,
            }));
        }
    }
    Ok(FullSyncSnapshot {
        maybe_drive,
        maybe_acc,
        snapshot_start_page_token,
        preloaded_subtrees,
    })
}

/// Re-verifies `gd_drives.start_page_token` after re-acquiring `strm_dir_locks` following
/// deferred metadata transfers. Preserves strict `strm_dir_locks -> drive_locks` ordering and
/// reads only local SQLite state to rebuild expected STRM/metadata sets on token drift.
pub(super) async fn refresh_expected_sets_if_token_drifted(
    coord: &SyncCoordinator,
    task: &SyncTask,
    ctx: &FullSyncRunCtx<'_>,
    base_strm_root: &Path,
    mappings: &[TaskFolderMapping],
    snapshot: &mut FullSyncSnapshot,
    state: &mut FullSyncRunState,
) -> Result<()> {
    if ctx.drive_lock_held || task.drive_id.is_empty() {
        return Ok(());
    }
    let Some(snapshot_token) = snapshot.snapshot_start_page_token.clone() else {
        return Ok(());
    };

    let drive_lock = coord.lock_for_drive(&task.drive_id);
    let refreshed = {
        let _drive_guard = match lock_mutex_cancellable(&drive_lock, Some(ctx.task_ctrl)).await {
            Ok(guard) => guard,
            Err(_) if ctx.task_ctrl.is_cancelled() => {
                state.was_cancelled = true;
                return Ok(());
            }
            Err(e) => return Err(e),
        };
        let did = task.drive_id.clone();
        let snap_tok = snapshot_token.clone();
        let mappings_owned = mappings.to_vec();
        coord
            .db
            .run_blocking(move |db| {
                reload_subtrees_on_token_drift_blocking(&db, &did, &snap_tok, &mappings_owned)
            })
            .await?
    };

    let Some((current_drive, reloaded_subtrees)) = refreshed else {
        return Ok(());
    };

    let new_token = current_drive.start_page_token.clone();
    tracing::info!(
        task_id = %task.id,
        drive_id = %current_drive.drive_id,
        snapshot_token = %snapshot_token,
        current_token = %new_token,
        "Drive start_page_token drifted during full sync metadata transfer; rebuilding expected path sets from SQLite"
    );

    let base_root_owned = base_strm_root.to_path_buf();
    let mappings_owned = mappings.to_vec();
    let rules_owned = ctx.rules.clone();
    let skip_bdmv = task.skip_bdmv_fragments;
    let ctrl_owned = ctx.task_ctrl.clone();
    let rebuilt = tokio::task::spawn_blocking(move || {
        rebuild_expected_sets_blocking(
            &base_root_owned,
            &mappings_owned,
            &reloaded_subtrees,
            &rules_owned,
            skip_bdmv,
            &ctrl_owned,
        )
    })
    .await
    .map_err(|e| anyhow!("重建期望路径集合任务异常: {}", e))??;

    if rebuilt.cancelled {
        state.was_cancelled = true;
        return Ok(());
    }

    state.expected_strm_paths = rebuilt.expected_strm_paths;
    state.expected_meta_paths = rebuilt.expected_meta_paths;
    for (cloud_dir, folder_id) in rebuilt.folder_id_entries {
        state.folder_id_cache.entry(cloud_dir).or_insert(folder_id);
    }
    snapshot.snapshot_start_page_token = Some(new_token);
    snapshot.maybe_drive = Some(current_drive);
    Ok(())
}

fn reload_subtrees_on_token_drift_blocking(
    db: &BlockingReadDb,
    did: &str,
    snapshot_token: &str,
    mappings: &[TaskFolderMapping],
) -> Result<Option<(DriveRecord, Vec<PreloadedSubtree>)>> {
    let Some(current_drive) = db.get_drive(did)? else {
        return Ok(None);
    };
    if current_drive.start_page_token == snapshot_token {
        return Ok(None);
    }
    if current_drive.total_nodes == 0 {
        bail!(
            "网盘 '{}' 本地目录树已被清空，已中止孤儿清理以防止误删",
            current_drive.drive_name
        );
    }
    let mut subtrees = Vec::with_capacity(mappings.len());
    for m in mappings {
        let root_folder_id = resolve_mapping_root_folder_id(db, &current_drive, m, None)?;
        let items =
            db.list_subtree_files_with_rel_path(&current_drive.drive_id, &root_folder_id)?;
        subtrees.push(PreloadedSubtree {
            root_folder_id,
            items,
        });
    }
    Ok(Some((current_drive, subtrees)))
}

fn rebuild_expected_sets_blocking(
    base_strm_root: &Path,
    mappings: &[TaskFolderMapping],
    subtrees: &[PreloadedSubtree],
    rules: &FullSyncRules,
    skip_bdmv_fragments: bool,
    ctrl: &JobControl,
) -> Result<RebuiltExpectedSets> {
    let mut expected_strm_paths = PathLookupSet::new();
    let mut expected_meta_paths = PathLookupSet::new();
    let mut folder_id_entries: HashMap<String, Option<String>> = HashMap::new();
    let mut cancelled = false;

    for (m, preloaded) in mappings.iter().zip(subtrees.iter()) {
        if ctrl.is_cancelled() {
            cancelled = true;
            break;
        }
        let m_strm_root =
            SyncCoordinator::resolve_mapping_strm_root(base_strm_root, &m.strm_sub_dir);
        let mut strm_validator = ScopedRootValidator::new(&m_strm_root)?;
        populate_folder_id_cache(&mut folder_id_entries, &m.cloud_path, preloaded);

        for (node, rel_path) in &preloaded.items {
            if ctrl.is_cancelled() {
                cancelled = true;
                break;
            }
            if node.is_dir
                || is_excluded_by_keywords(rel_path, &rules.exclude_kws)
                || (skip_bdmv_fragments && is_bdmv_or_dvd_fragment(rel_path))
            {
                continue;
            }
            let ext = file_ext_lower(&node.name);
            if rules.strm_exts.contains(&ext) {
                if node.size > 0 && node.size < rules.min_bytes {
                    continue;
                }
                if let Ok(sp) = strm_validator.target_strm_path(rel_path) {
                    expected_strm_paths.insert(sp);
                }
            } else if rules.meta_exts.contains(&ext) {
                if let Ok(dst_meta) = SyncCoordinator::join_rel(&m_strm_root, rel_path) {
                    expected_meta_paths.insert(dst_meta);
                }
            }
        }
        if cancelled {
            break;
        }
    }

    Ok(RebuiltExpectedSets {
        expected_strm_paths,
        expected_meta_paths,
        folder_id_entries,
        cancelled,
    })
}

fn resolve_mapping_root_folder_id(
    db: &BlockingReadDb,
    drive: &DriveRecord,
    m: &TaskFolderMapping,
    active_overlay: Option<&StagedTreeOverlay>,
) -> Result<String> {
    if !m.cloud_folder_id.trim().is_empty() {
        return Ok(m.cloud_folder_id.trim().to_string());
    }
    let found = if let Some(ov) = active_overlay {
        ov.find_folder_id_by_path(db, &drive.drive_id, &m.cloud_path)?
    } else {
        db.find_folder_id_by_path(&drive.drive_id, &m.cloud_path)?
    };
    found.ok_or_else(|| {
        anyhow!(
            "在网盘 '{}' 目录树中未找到路径 '{}'",
            drive.drive_name,
            m.cloud_path
        )
    })
}

pub(super) fn populate_folder_id_cache(
    folder_id_cache: &mut HashMap<String, Option<String>>,
    mapping_cloud_path: &str,
    preloaded: &PreloadedSubtree,
) {
    folder_id_cache
        .entry(mapping_cloud_path.to_string())
        .or_insert_with(|| Some(preloaded.root_folder_id.clone()));
    let trimmed_root = mapping_cloud_path.trim_end_matches('/');
    for (node, rel_path) in &preloaded.items {
        if node.is_dir {
            let full_dir_cp = format!("{}/{}", trimmed_root, rel_path);
            // Keep the first ID for duplicate sibling directories to match SQLite LIMIT 1.
            folder_id_cache
                .entry(full_dir_cp)
                .or_insert_with(|| Some(node.id.clone()));
        }
    }
}
