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
        let sp_io = crate::path_utils::to_windows_io_path(&sp_bg);
        if !sp_io.exists() {
            return (false, remove_errors);
        }
        if dry_run {
            return (true, remove_errors);
        }
        match std::fs::read(sp_io.as_ref()) {
            Ok(c) => {
                if let Err(err) = crate::path_utils::atomic_write_file(&sp_bg, &c) {
                    tracing::warn!(
                        path = %sp_bg.display(),
                        error = %err,
                        "Failed to atomically refresh wash-upgrade STRM file"
                    );
                    remove_errors.push(format!("刷新洗版 STRM 文件失败: {}", err));
                }
            }
            Err(err) if err.kind() == std::io::ErrorKind::NotFound => {
                return (false, remove_errors);
            }
            Err(err) => {
                tracing::warn!(
                    path = %sp_bg.display(),
                    error = %err,
                    "Failed to read wash-upgrade STRM file"
                );
                remove_errors.push(format!("读取洗版 STRM 文件失败: {}", err));
            }
        }
        let (Some(pdir), Some(stem)) = (sp_bg.parent(), sp_bg.file_stem().and_then(|s| s.to_str()))
        else {
            return (true, remove_errors);
        };
        let pdir_io = crate::path_utils::to_windows_io_path(pdir);
        if let Ok(rd) = std::fs::read_dir(pdir_io.as_ref()) {
            for e in rd.flatten() {
                let fnm = e.file_name().to_string_lossy().to_string();
                if is_paired_to_stem(&fnm, stem) && is_stream_tech_cache(&fnm) {
                    let is_regular_file = e.file_type().map(|ft| ft.is_file()).unwrap_or(false);
                    if !is_regular_file {
                        continue;
                    }
                    let entry_path = e.path();
                    let entry_io = crate::path_utils::to_windows_io_path(&entry_path);
                    match std::fs::remove_file(entry_io.as_ref()) {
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

#[cfg(test)]
mod tests {
    use super::*;
    use crate::engine::task_apply::test_harness::make_test_node;
    use tempfile::TempDir;

    fn mk_change(rel: &str) -> ResolvedCloudChange {
        ResolvedCloudChange {
            file_id: "f_wash".into(),
            is_dir: false,
            old_path: Some(format!("/Movies/{rel}")),
            new_path: Some(format!("/Movies/{rel}")),
            old_parent_id: "drv1".into(),
            old_name: rel.into(),
            old_md5: "old_md5".into(),
            old_size: 1000,
            new_node: None,
            deleted_subtree_files: 0,
        }
    }

    #[tokio::test]
    async fn refresh_wash_upgrade_strm_handles_missing_dry_run_real_and_unsafe() {
        let tmp = TempDir::new().unwrap();
        let strm_root = tmp.path().join("strm");
        std::fs::create_dir_all(&strm_root).unwrap();
        let node = make_test_node("f_wash", "drv1", "drv1", "Film.mkv", false, 2048, "new_md5");
        let ch = mk_change("Film.mkv");

        // Non-existent local STRM is a no-op.
        let mut stats = SyncExecutionStats::default();
        let mut plan = TaskApplyPlan::default();
        refresh_wash_upgrade_strm(
            &ch, &node, "Film.mkv", &strm_root, false, &mut stats, &mut plan,
        )
        .await
        .unwrap();
        assert_eq!(stats.wash_upgrades_refreshed, 0);
        assert!(plan.downstream_events.is_empty());

        // Create STRM + paired tech cache + paired nfo/srt.
        let strm_file = strm_root.join("Film.strm");
        let tech_cache = strm_root.join("Film-mediainfo.json");
        let bif_cache = strm_root.join("Film.bif");
        let paired_nfo = strm_root.join("Film.nfo");
        std::fs::write(&strm_file, "https://example.com/Film.mkv").unwrap();
        std::fs::write(&tech_cache, "{}").unwrap();
        std::fs::write(&bif_cache, "bif").unwrap();
        std::fs::write(&paired_nfo, "<movie/>").unwrap();

        // Dry run records stats and event without deleting cache files.
        let mut dry_stats = SyncExecutionStats::default();
        let mut dry_plan = TaskApplyPlan::default();
        refresh_wash_upgrade_strm(
            &ch,
            &node,
            "Film.mkv",
            &strm_root,
            true,
            &mut dry_stats,
            &mut dry_plan,
        )
        .await
        .unwrap();
        assert_eq!(dry_stats.wash_upgrades_refreshed, 1);
        assert_eq!(dry_plan.downstream_events.len(), 1);
        assert_eq!(dry_plan.downstream_events[0].action, "wash_upgrade");
        assert!(tech_cache.exists());
        assert!(bif_cache.exists());

        // Real run refreshes STRM content and removes paired tech cache while preserving .nfo.
        let mut real_stats = SyncExecutionStats::default();
        let mut real_plan = TaskApplyPlan::default();
        refresh_wash_upgrade_strm(
            &ch,
            &node,
            "Film.mkv",
            &strm_root,
            false,
            &mut real_stats,
            &mut real_plan,
        )
        .await
        .unwrap();
        assert_eq!(real_stats.wash_upgrades_refreshed, 1);
        assert_eq!(real_stats.sample_actions, vec!["[洗版刷新] Film.mkv"]);
        assert_eq!(
            std::fs::read_to_string(&strm_file).unwrap(),
            "https://example.com/Film.mkv"
        );
        assert!(!tech_cache.exists());
        assert!(!bif_cache.exists());
        assert!(paired_nfo.exists());

        // Unsafe path records error without incrementing wash_upgrades_refreshed.
        let mut err_stats = SyncExecutionStats::default();
        let mut err_plan = TaskApplyPlan::default();
        refresh_wash_upgrade_strm(
            &ch,
            &node,
            "../Escape.mkv",
            &strm_root,
            false,
            &mut err_stats,
            &mut err_plan,
        )
        .await
        .unwrap();
        assert_eq!(err_stats.wash_upgrades_refreshed, 0);
        assert_eq!(err_stats.errors.len(), 1);
    }

    #[cfg(unix)]
    #[tokio::test]
    async fn refresh_wash_upgrade_strm_skips_symlinked_tech_cache() {
        let tmp = TempDir::new().unwrap();
        let strm_root = tmp.path().join("strm");
        let outside = tmp.path().join("outside");
        std::fs::create_dir_all(&strm_root).unwrap();
        std::fs::create_dir_all(&outside).unwrap();

        let strm_file = strm_root.join("Film.strm");
        let outside_target = outside.join("keep.json");
        let symlink_cache = strm_root.join("Film-mediainfo.json");
        std::fs::write(&strm_file, "https://example.com/Film.mkv").unwrap();
        std::fs::write(&outside_target, "{}").unwrap();
        std::os::unix::fs::symlink(&outside_target, &symlink_cache).unwrap();

        let node = make_test_node("f_wash", "drv1", "drv1", "Film.mkv", false, 2048, "new_md5");
        let ch = mk_change("Film.mkv");
        let mut stats = SyncExecutionStats::default();
        let mut plan = TaskApplyPlan::default();
        refresh_wash_upgrade_strm(
            &ch, &node, "Film.mkv", &strm_root, false, &mut stats, &mut plan,
        )
        .await
        .unwrap();

        assert_eq!(stats.wash_upgrades_refreshed, 1);
        assert!(stats.errors.is_empty());
        assert!(symlink_cache.symlink_metadata().is_ok());
        assert!(outside_target.exists());
    }
}
