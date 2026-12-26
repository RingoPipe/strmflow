use super::super::SyncCoordinator;
use super::local_scan;
use super::state::{FullSyncRunCtx, FullSyncRunState, FullSyncSnapshot, TreeMappingTarget};
use super::tree_reconcile;
use crate::models::{SyncTask, SyncTriggerMode, TaskFolderMapping};
use anyhow::{anyhow, Result};
use std::path::Path;

pub(super) async fn reconcile_full_sync_mappings(
    coord: &SyncCoordinator,
    task: &SyncTask,
    ctx: &FullSyncRunCtx<'_>,
    base_strm_root: &Path,
    mappings: &[TaskFolderMapping],
    snapshot: &mut FullSyncSnapshot,
    state: &mut FullSyncRunState,
) -> Result<()> {
    let drive_name_str = snapshot
        .maybe_drive
        .as_ref()
        .map(|d| d.drive_name.as_str())
        .unwrap_or("");

    for (m_idx, m) in mappings.iter().enumerate() {
        if ctx.task_ctrl.is_cancelled() {
            state.was_cancelled = true;
            break;
        }
        let m_strm_root =
            SyncCoordinator::resolve_mapping_strm_root(base_strm_root, &m.strm_sub_dir);
        if !ctx.dry_run {
            let root_to_create = m_strm_root.clone();
            tokio::task::spawn_blocking(move || {
                crate::path_utils::create_dir_all_inheriting_perms(&root_to_create)
            })
            .await
            .map_err(|e| anyhow!("创建输出目录任务异常: {}", e))??;
        }
        if !state.scanned_roots.iter().any(|(r, _)| r == &m_strm_root) {
            state
                .scanned_roots
                .push((m_strm_root.clone(), m.cloud_path.clone()));
        }

        let mut scoped_task = task.clone();
        scoped_task.local_mount_root =
            SyncCoordinator::resolve_mapping_mount_root(task, drive_name_str, m);

        if ctx.mode == SyncTriggerMode::FullLocal {
            local_scan::run_full_local_mapping_scan(
                coord,
                task,
                &scoped_task,
                &m_strm_root,
                ctx,
                state,
            )
            .await?;
        } else {
            let drive = snapshot
                .maybe_drive
                .as_ref()
                .ok_or_else(|| anyhow!("该任务未绑定云端网盘"))?;
            if drive.provider_type == crate::models::CloudProviderType::GoogleDrive {
                let _acc = snapshot
                    .maybe_acc
                    .as_ref()
                    .ok_or_else(|| anyhow!("该网盘绑定的 Google 账号不存在"))?;
            }
            let preloaded = snapshot
                .preloaded_subtrees
                .get_mut(m_idx)
                .and_then(|slot| slot.take())
                .ok_or_else(|| anyhow!("目录树快照缺失"))?;
            let target = TreeMappingTarget {
                drive,
                mapping: m,
                m_strm_root: &m_strm_root,
            };
            tree_reconcile::run_full_tree_mapping_reconcile(
                coord,
                &scoped_task,
                &target,
                preloaded,
                ctx,
                state,
            )
            .await?;
        }
    }
    Ok(())
}
