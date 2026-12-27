use super::super::state::{FullSyncRules, FullSyncRunState, LocalOnlyMetaItem, OrphanScanResult};
use crate::engine::full_sync::META_STAGE_DIR_PREFIX;
use crate::engine::media_migrate::MOVE_STASH_DIR_NAME;
use crate::engine::SyncCoordinator;
use crate::job_control::JobControl;
use crate::models::{SyncExecutionStats, SyncTask};
use crate::path_utils::PathLookupSet;
use crate::strm::file_ext_lower;
use anyhow::{anyhow, Result};
use std::collections::HashSet;
use std::path::PathBuf;
use std::sync::Arc;
use std::time::Instant;
use walkdir::WalkDir;

pub(in crate::engine::full_sync_exec) async fn scan_orphan_files(
    coord: &SyncCoordinator,
    task: &SyncTask,
    rules: &FullSyncRules,
    task_ctrl: &Arc<JobControl>,
    state: &mut FullSyncRunState,
) -> Result<OrphanScanResult> {
    let started = Instant::now();
    let expected_strm_count = state.expected_strm_paths.len();
    // CRITICAL: Never run orphan cleanup if cancelled midway, otherwise un-scanned
    // existing STRMs would be falsely treated as orphans and deleted.
    if state.was_cancelled {
        record_cancelled_orphan_skip(coord, task, &mut state.stats);
        return Ok(OrphanScanResult {
            expected_strm_count,
            stale_strms: Vec::new(),
            local_only_metas: Vec::new(),
        });
    }

    let roots_bg = state.scanned_roots.clone();
    let exp_strms_bg = std::mem::take(&mut state.expected_strm_paths);
    let exp_metas_bg = std::mem::take(&mut state.expected_meta_paths);
    let meta_exts_bg = rules.meta_exts.clone();
    let ctrl_bg = task_ctrl.clone();
    let (scan_result, orphan_cancelled) = tokio::task::spawn_blocking(move || {
        scan_orphan_files_blocking(
            &roots_bg,
            &exp_strms_bg,
            &exp_metas_bg,
            &meta_exts_bg,
            &ctrl_bg,
        )
    })
    .await
    .map_err(|e| anyhow!("孤儿扫描任务异常: {}", e))?;

    if orphan_cancelled {
        state.was_cancelled = true;
        record_cancelled_orphan_skip(coord, task, &mut state.stats);
        return Ok(OrphanScanResult {
            expected_strm_count,
            stale_strms: Vec::new(),
            local_only_metas: Vec::new(),
        });
    }
    tracing::debug!(
        task = %task.name,
        expected_strms = scan_result.expected_strm_count,
        stale_strms = scan_result.stale_strms.len(),
        local_only_metas = scan_result.local_only_metas.len(),
        latency_ms = %started.elapsed().as_millis(),
        "全量同步孤儿与本地元数据扫描完成"
    );
    Ok(scan_result)
}

fn normalized_path_depth(norm_key: &str) -> usize {
    norm_key.split('/').filter(|seg| !seg.is_empty()).count()
}

pub(in crate::engine::full_sync_exec) fn scan_orphan_files_blocking(
    roots: &[(PathBuf, String)],
    expected_strms: &PathLookupSet,
    expected_metas: &PathLookupSet,
    meta_exts: &HashSet<String>,
    ctrl: &JobControl,
) -> (OrphanScanResult, bool) {
    // Walk deepest mapping roots first and track visited normalized paths so overlapping
    // parent/child roots record each file once and attribute nested metadata to the deepest root.
    let mut ordered_roots: Vec<(&PathBuf, &String, usize, usize)> = roots
        .iter()
        .map(|(root, cloud_path)| {
            let norm_key = SyncCoordinator::normalize_strm_dir_key(root);
            let depth = normalized_path_depth(&norm_key);
            (root, cloud_path, depth, norm_key.len())
        })
        .collect();
    ordered_roots.sort_by(|a, b| b.2.cmp(&a.2).then_with(|| b.3.cmp(&a.3)));

    let mut visited_files: HashSet<String> = HashSet::new();
    let mut stale_strms: Vec<(PathBuf, PathBuf)> = Vec::new();
    let mut local_only_metas: Vec<LocalOnlyMetaItem> = Vec::new();
    let mut cancelled = false;
    for (m_strm_root, m_cloud_path, _, _) in ordered_roots {
        if ctrl.is_cancelled() {
            cancelled = true;
            break;
        }
        if !m_strm_root.exists() {
            continue;
        }
        for entry in WalkDir::new(m_strm_root)
            .into_iter()
            .filter_entry(|e| {
                let name = e.file_name().to_string_lossy();
                !(e.file_type().is_dir()
                    && (name.starts_with(META_STAGE_DIR_PREFIX) || name == MOVE_STASH_DIR_NAME))
            })
            .flatten()
        {
            if ctrl.is_cancelled() {
                cancelled = true;
                break;
            }
            if !entry.file_type().is_file() {
                continue;
            }
            let p = entry.path().to_path_buf();
            let visited_key = SyncCoordinator::normalize_strm_dir_key(&p);
            if !visited_files.insert(visited_key) {
                continue;
            }
            let fname = entry.file_name().to_string_lossy();
            let ext = file_ext_lower(&fname);
            if ext == ".strm" {
                if !expected_strms.contains(&p) {
                    stale_strms.push((p, m_strm_root.clone()));
                }
            } else if meta_exts.contains(&ext) && !expected_metas.contains(&p) {
                if let Ok(rel_os) = p.strip_prefix(m_strm_root) {
                    let rel_s = rel_os.to_string_lossy().replace('\\', "/");
                    local_only_metas.push(LocalOnlyMetaItem {
                        local_path: p,
                        rel_path: rel_s,
                        ext,
                        cloud_path: m_cloud_path.clone(),
                    });
                }
            }
        }
        if cancelled {
            break;
        }
    }
    (
        OrphanScanResult {
            expected_strm_count: expected_strms.len(),
            stale_strms,
            local_only_metas,
        },
        cancelled,
    )
}

fn record_cancelled_orphan_skip(
    coord: &SyncCoordinator,
    task: &SyncTask,
    stats: &mut SyncExecutionStats,
) {
    stats
        .sample_actions
        .push("[已手动停止] 已跳过孤儿清理阶段，本次已生成的 STRM 已保留".into());
    coord.emit_log(
        "WARN",
        "TaskSync",
        format!(
            "任务 '{}' 已手动停止，安全跳过孤儿清理（本次已新建 {} STRM）",
            task.name, stats.strm_created
        ),
    );
}
