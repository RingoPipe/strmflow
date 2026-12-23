use super::super::state::{FullSyncRunCtx, FullSyncRunState, FullSyncSnapshot, PreloadedSubtree};
use super::expected_sets::rebuild_expected_sets_blocking;
use super::folders::resolve_mapping_root_folder_id;
use crate::db::BlockingReadDb;
use crate::engine::locks::lock_mutex_cancellable;
use crate::engine::SyncCoordinator;
use crate::models::{DriveRecord, SyncTask, TaskFolderMapping};
use anyhow::{anyhow, bail, Result};
use std::path::Path;

/// Re-verifies `gd_drives.start_page_token` after re-acquiring `strm_dir_locks` following
/// deferred metadata transfers. Preserves strict `strm_dir_locks -> drive_locks` ordering and
/// reads only local SQLite state to rebuild expected STRM/metadata sets on token drift.
pub(in super::super) async fn refresh_expected_sets_if_token_drifted(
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
