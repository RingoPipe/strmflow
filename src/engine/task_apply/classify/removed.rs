use super::super::super::overlay::ResolvedCloudChange;
use super::super::super::{SyncCoordinator, MAX_SAMPLE_ACTIONS};
use super::super::deletes::{enqueue_folder_delete_if_exists, path_exists_or_inaccessible};
use super::super::state::{PendingMetaDelete, PendingStrmDelete, TaskApplyPlan, TaskClassifyCtx};
use super::helpers::has_surviving_sibling;
use crate::metadata::{evaluate_alive_metadata, AliveMetaDecision, AliveMetaInput};
use crate::models::{DownstreamChangeEvent, SyncExecutionStats};
use crate::strm::{file_ext_lower, target_strm_file_path_async};
use anyhow::Result;

pub(super) async fn classify_removed_change(
    ch: &ResolvedCloudChange,
    o_rel: String,
    ctx: &TaskClassifyCtx<'_>,
    stats: &mut SyncExecutionStats,
    plan: &mut TaskApplyPlan,
) -> Result<()> {
    if has_surviving_sibling(ch, ctx.apply_snapshot) {
        stats.duplicate_siblings_spared += 1;
        if stats.sample_actions.len() < MAX_SAMPLE_ACTIONS {
            stats
                .sample_actions
                .push(format!("[同名保护] 忽略删除 '{}'", o_rel));
        }
        return Ok(());
    }

    let cloud_fp = format!("{}/{}", ctx.monitor_prefix.trim_end_matches('/'), o_rel);
    if ch.is_dir {
        enqueue_folder_delete_if_exists(
            ctx.m_strm_root,
            o_rel,
            cloud_fp,
            "Skipping unsafe folder delete path in incremental sync",
            "统计待删目录 STRM 数量任务异常",
            stats,
            plan,
        )
        .await?;
        return Ok(());
    }

    let ext = file_ext_lower(&ch.old_name);
    if ctx.rules.strm_exts.contains(&ext) {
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
                    "Skipping unsafe STRM delete path in incremental sync"
                );
                stats.errors.push(format!("{}: {}", o_rel, e));
            }
        }
    } else if ctx.rules.meta_exts.contains(&ext) {
        let local_meta =
            match SyncCoordinator::join_rel_async(ctx.m_strm_root.to_path_buf(), o_rel.clone())
                .await
            {
                Ok(p) => p,
                Err(e) => {
                    tracing::warn!(
                        rel = %o_rel,
                        error = %e,
                        "Skipping unsafe metadata delete path in incremental sync"
                    );
                    stats.errors.push(format!("{}: {}", o_rel, e));
                    return Ok(());
                }
            };
        let local_meta_exists = tokio::fs::try_exists(&local_meta).await.unwrap_or(false);
        let dec = evaluate_alive_metadata(
            ctx.scoped_task,
            AliveMetaInput {
                cloud_exists: false,
                local_exists: local_meta_exists,
                same_content: false,
                cloud_mtime: 0,
                local_mtime: 0,
                cloud_explicitly_deleted_event: true,
                allowed_for_upload: false,
            },
        );
        if dec == AliveMetaDecision::DeleteLocal && local_meta_exists {
            let local_path_str = local_meta.to_string_lossy().to_string();
            plan.pending_meta_deletes.push(PendingMetaDelete {
                local_path: local_meta,
                rel_label: o_rel.clone(),
                error_prefix: "删除本地元数据失败",
                sample_action: Some(format!("[-元数据] {}", o_rel)),
                downstream_event: Some(DownstreamChangeEvent {
                    action: "delete".into(),
                    media_kind: "metadata".into(),
                    is_dir: false,
                    cloud_rel_path: ch.old_path.clone().unwrap_or_default(),
                    local_path: local_path_str,
                    file_size: 0,
                }),
            });
        }
    }
    Ok(())
}
