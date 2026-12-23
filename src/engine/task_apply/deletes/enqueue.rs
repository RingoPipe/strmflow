use super::super::state::{
    PendingFolderDelete, PendingMetaDelete, PendingStrmDelete, TaskApplyPlan, TaskClassifyCtx,
};
use super::probe::path_exists_or_inaccessible;
use crate::engine::overlay::ResolvedCloudChange;
use crate::engine::SyncCoordinator;
use crate::metadata::count_surviving_main_strms;
use crate::models::SyncExecutionStats;
use crate::strm::{file_ext_lower, target_strm_file_path_async};
use anyhow::{anyhow, Result};
use std::path::Path;

pub(in super::super) async fn handle_moved_file_old_location(
    ch: &ResolvedCloudChange,
    o_rel: String,
    cloud_fp: String,
    ctx: &TaskClassifyCtx<'_>,
    stats: &mut SyncExecutionStats,
    plan: &mut TaskApplyPlan,
) -> Result<()> {
    let old_ext = file_ext_lower(&ch.old_name);
    if ctx.rules.strm_exts.contains(&old_ext) {
        match target_strm_file_path_async(ctx.m_strm_root.to_path_buf(), o_rel.clone()).await {
            Ok(sp) => {
                if path_exists_or_inaccessible(&sp).await {
                    plan.pending_strm_deletes.push(PendingStrmDelete {
                        local_path: sp,
                        rel_label: o_rel,
                        mapping_strm_root: ctx.m_strm_root.to_path_buf(),
                        cloud_full_path: cloud_fp,
                    });
                }
            }
            Err(e) => {
                tracing::warn!(
                    rel = %o_rel,
                    error = %e,
                    "Skipping unsafe old STRM delete path on move/rename"
                );
                stats.errors.push(format!("{}: {}", o_rel, e));
            }
        }
    } else if ctx.rules.meta_exts.contains(&old_ext) {
        let old_meta =
            match SyncCoordinator::join_rel_async(ctx.m_strm_root.to_path_buf(), o_rel.clone())
                .await
            {
                Ok(p) => p,
                Err(e) => {
                    tracing::warn!(
                        rel = %o_rel,
                        error = %e,
                        "Skipping unsafe old metadata delete path on move/rename"
                    );
                    stats.errors.push(format!("{}: {}", o_rel, e));
                    return Ok(());
                }
            };
        if tokio::fs::try_exists(&old_meta).await.unwrap_or(false) {
            plan.pending_meta_deletes.push(PendingMetaDelete {
                local_path: old_meta,
                rel_label: o_rel,
                error_prefix: "清理迁移旧元数据失败",
                sample_action: None,
                downstream_event: None,
            });
        }
    }
    Ok(())
}

pub(in super::super) async fn enqueue_folder_delete_if_exists(
    m_strm_root: &Path,
    o_rel: String,
    cloud_fp: String,
    warn_msg: &str,
    err_prefix: &str,
    stats: &mut SyncExecutionStats,
    plan: &mut TaskApplyPlan,
) -> Result<()> {
    let root_bg = m_strm_root.to_path_buf();
    let rel_bg = o_rel.clone();
    let folder_probe = tokio::task::spawn_blocking(move || {
        let local_folder = SyncCoordinator::join_rel(&root_bg, &rel_bg)?;
        let est_opt = if local_folder.exists() {
            Some(count_surviving_main_strms(&local_folder))
        } else {
            None
        };
        Ok::<_, anyhow::Error>((local_folder, est_opt))
    })
    .await
    .map_err(|e| anyhow!("{}: {}", err_prefix, e))?;

    match folder_probe {
        Ok((local_folder, Some(est_strms))) => {
            plan.pending_folder_deletes.push(PendingFolderDelete {
                local_path: local_folder,
                rel_label: o_rel,
                est_strm_count: est_strms,
                mapping_strm_root: m_strm_root.to_path_buf(),
                cloud_full_path: cloud_fp,
            });
        }
        Ok((_, None)) => {}
        Err(e) => {
            tracing::warn!(rel = %o_rel, error = %e, "{}", warn_msg);
            stats.errors.push(format!("{}: {}", o_rel, e));
        }
    }
    Ok(())
}
