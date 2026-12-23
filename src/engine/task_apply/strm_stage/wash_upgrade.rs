use super::super::super::overlay::ResolvedCloudChange;
use super::super::super::MAX_SAMPLE_ACTIONS;
use super::super::state::TaskApplyPlan;
use crate::metadata::{is_paired_to_stem, is_stream_tech_cache};
use crate::models::{CloudNode, DownstreamChangeEvent, SyncExecutionStats};
use crate::strm::target_strm_file_path_async;
use anyhow::{anyhow, Result};
use std::path::Path;

pub(in super::super) async fn refresh_wash_upgrade_strm(
    ch: &ResolvedCloudChange,
    node: &CloudNode,
    n_rel: &str,
    m_strm_root: &Path,
    dry_run: bool,
    stats: &mut SyncExecutionStats,
    plan: &mut TaskApplyPlan,
) -> Result<()> {
    let sp = match target_strm_file_path_async(m_strm_root.to_path_buf(), n_rel.to_string()).await {
        Ok(p) => p,
        Err(e) => {
            tracing::warn!(
                rel = %n_rel,
                error = %e,
                "Skipping unsafe wash-upgrade STRM path"
            );
            stats.errors.push(format!("{}: {}", n_rel, e));
            return Ok(());
        }
    };
    let sp_bg = sp.clone();
    let (refreshed, remove_errors) = tokio::task::spawn_blocking(move || {
        let mut remove_errors = Vec::new();
        if !sp_bg.exists() {
            return (false, remove_errors);
        }
        if dry_run {
            return (true, remove_errors);
        }
        if let Ok(c) = std::fs::read(&sp_bg) {
            if let Err(err) = crate::path_utils::atomic_write_file(&sp_bg, &c) {
                tracing::warn!(
                    path = %sp_bg.display(),
                    error = %err,
                    "Failed to atomically refresh wash-upgrade STRM file"
                );
            }
        }
        let (Some(pdir), Some(stem)) = (sp_bg.parent(), sp_bg.file_stem().and_then(|s| s.to_str()))
        else {
            return (true, remove_errors);
        };
        if let Ok(rd) = std::fs::read_dir(pdir) {
            for e in rd.flatten() {
                let fnm = e.file_name().to_string_lossy().to_string();
                if is_paired_to_stem(&fnm, stem) && is_stream_tech_cache(&fnm) {
                    match std::fs::remove_file(e.path()) {
                        Ok(()) => {}
                        Err(err) if err.kind() == std::io::ErrorKind::NotFound => {}
                        Err(err) => {
                            remove_errors.push(format!("清理洗版缓存文件失败 {}: {}", fnm, err));
                        }
                    }
                }
            }
        }
        (true, remove_errors)
    })
    .await
    .map_err(|e| anyhow!("洗版刷新本地 STRM 任务异常: {}", e))?;

    stats.errors.extend(remove_errors);

    if refreshed {
        stats.wash_upgrades_refreshed += 1;
        if stats.sample_actions.len() < MAX_SAMPLE_ACTIONS {
            stats.sample_actions.push(format!("[洗版刷新] {}", n_rel));
        }
        plan.downstream_events.push(DownstreamChangeEvent {
            action: "wash_upgrade".into(),
            media_kind: "strm".into(),
            is_dir: false,
            cloud_rel_path: ch.new_path.clone().unwrap_or_default(),
            local_path: sp.to_string_lossy().to_string(),
            file_size: node.size,
        });
    }
    Ok(())
}
