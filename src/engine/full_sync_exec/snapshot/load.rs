use super::super::state::{FullSyncSnapshot, PreloadedSubtree};
use super::folders::resolve_mapping_root_folder_id;
use crate::db::BlockingReadDb;
use crate::engine::locks::lock_mutex_cancellable;
use crate::engine::overlay::StagedTreeOverlay;
use crate::engine::SyncCoordinator;
use crate::job_control::JobControl;
use crate::models::{SyncTask, SyncTriggerMode, TaskFolderMapping};
use anyhow::{anyhow, bail, Result};
use std::sync::Arc;

pub(in super::super) async fn load_full_sync_snapshot(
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
        if d.provider_type == crate::models::CloudProviderType::GoogleDrive {
            db.get_account(&d.account_id)?
        } else {
            None
        }
    } else {
        None
    };
    let mut snapshot_start_page_token = None;
    let mut preloaded_subtrees: Vec<Option<PreloadedSubtree>> = Vec::with_capacity(mappings.len());
    if !is_full_local {
        let drive = maybe_drive
            .as_ref()
            .ok_or_else(|| anyhow!("该任务未绑定云端网盘"))?;
        if drive.provider_type == crate::models::CloudProviderType::GoogleDrive {
            let _acc = maybe_acc
                .as_ref()
                .ok_or_else(|| anyhow!("该网盘绑定的 Google 账号不存在"))?;
        }
        if drive.total_nodes == 0 {
            bail!(
                "网盘 '{}' 本地尚未建立目录树，请先执行全量拉取目录树",
                drive.drive_name
            );
        }
        if drive
            .provider_type
            .capabilities()
            .supports_incremental_cursor
        {
            snapshot_start_page_token = Some(drive.start_page_token.clone());
        }
        let active_overlay = window_overlay.and_then(|(exp_tok, ov)| {
            if drive
                .provider_type
                .capabilities()
                .supports_incremental_cursor
                && drive.start_page_token == *exp_tok
            {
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
