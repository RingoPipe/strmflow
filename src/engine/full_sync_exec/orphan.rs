use super::super::full_sync::META_STAGE_DIR_PREFIX;
use super::super::incremental::PendingBroadcast;
use super::super::locks::lock_mutex_cancellable;
use super::super::{SyncCoordinator, INCREMENTAL_DELETE_WINDOW_MINS, MAX_SAMPLE_ACTIONS};
use super::state::{
    FullSyncRules, FullSyncRunCtx, FullSyncRunState, LocalOnlyMetaItem, OrphanScanResult,
};
use crate::job_control::JobControl;
use crate::metadata::gc_after_strms_deleted_batch;
use crate::models::*;
use crate::path_utils::PathLookupSet;
use crate::strm::file_ext_lower;
use anyhow::{anyhow, Result};
use chrono::Utc;
use std::collections::{BTreeMap, HashSet};
use std::path::PathBuf;
use std::sync::Arc;
use uuid::Uuid;
use walkdir::WalkDir;

pub(super) async fn scan_orphan_files(
    coord: &SyncCoordinator,
    task: &SyncTask,
    rules: &FullSyncRules,
    task_ctrl: &Arc<JobControl>,
    state: &mut FullSyncRunState,
) -> Result<OrphanScanResult> {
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
    Ok(scan_result)
}

fn normalized_path_depth(norm_key: &str) -> usize {
    norm_key.split('/').filter(|seg| !seg.is_empty()).count()
}

pub(super) fn scan_orphan_files_blocking(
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
                !(e.file_type().is_dir()
                    && e.file_name()
                        .to_string_lossy()
                        .starts_with(META_STAGE_DIR_PREFIX))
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

pub(super) async fn execute_or_guard_orphan_strms(
    coord: &SyncCoordinator,
    task: &SyncTask,
    ctx: &FullSyncRunCtx<'_>,
    expected_strm_count: usize,
    stale_strms: Vec<(PathBuf, PathBuf)>,
    state: &mut FullSyncRunState,
) -> Result<Option<(PendingApprovalBatch, crate::engine::CircuitBreakerReason)>> {
    let dry_run = ctx.dry_run;
    let current_net_deletes = stale_strms.len().saturating_sub(state.stats.strm_created);
    let cb_reason = if dry_run || state.was_cancelled || current_net_deletes == 0 {
        None
    } else {
        let recent_net_deletes = coord.recent_task_delete_count(&task.id).await?;
        let total_existing =
            (expected_strm_count + stale_strms.len()).saturating_add(recent_net_deletes);
        SyncCoordinator::evaluate_circuit_breaker_with_window(
            task.circuit_breaker_enabled,
            task.max_delete_count,
            task.max_delete_ratio,
            current_net_deletes,
            recent_net_deletes,
            INCREMENTAL_DELETE_WINDOW_MINS,
            total_existing,
        )
    };

    if let Some(trigger) = cb_reason {
        let batch = PendingApprovalBatch {
            id: Uuid::new_v4().to_string(),
            kind: ApprovalBatchKind::DeleteCircuitBreaker,
            task_id: task.id.clone(),
            task_name: task.name.clone(),
            created_at: Utc::now(),
            reason: trigger.message,
            breaker_meta: Some(trigger.meta),
            delete_strm_paths: stale_strms
                .iter()
                .map(|(p, _)| p.to_string_lossy().to_string())
                .collect(),
            delete_folder_paths: Vec::new(),
            delete_meta_paths: Vec::new(),
            oversized_meta_items: Vec::new(),
        };
        state.stats.circuit_breaker_triggered = true;
        state.stats.pending_approval_id = Some(batch.id.clone());
        return Ok(Some((batch, trigger.reason)));
    }

    if stale_strms.is_empty() {
        return Ok(None);
    }

    let enable_gc = task.enable_paired_orphan_gc;
    let protect_subs = task.protect_subtitles_on_delete;
    let clean_empty = task.clean_empty_folders;
    let sample_room = MAX_SAMPLE_ACTIONS.saturating_sub(state.stats.sample_actions.len());
    let (deleted_cnt, gc_cnt, sample_actions, del_events) =
        tokio::task::spawn_blocking(move || {
            let mut del_cnt = 0usize;
            let mut gc_total = 0usize;
            let mut samples: Vec<String> = Vec::new();
            let mut events: Vec<DownstreamChangeEvent> = Vec::with_capacity(stale_strms.len());
            let mut gc_batches_by_root: BTreeMap<PathBuf, Vec<PathBuf>> = BTreeMap::new();
            for (sp, m_strm_root) in &stale_strms {
                if !dry_run {
                    let _ = std::fs::remove_file(sp);
                }
                del_cnt += 1;
                if samples.len() < sample_room {
                    samples.push(format!("[-失效STRM] {}", sp.display()));
                }
                events.push(DownstreamChangeEvent {
                    action: "delete".into(),
                    media_kind: "strm".into(),
                    is_dir: false,
                    cloud_rel_path: String::new(),
                    local_path: sp.to_string_lossy().to_string(),
                    file_size: 0,
                });
                if enable_gc {
                    gc_batches_by_root
                        .entry(m_strm_root.clone())
                        .or_default()
                        .push(sp.clone());
                }
            }
            for (m_strm_root, batch_paths) in gc_batches_by_root {
                if let Ok(gc_list) = gc_after_strms_deleted_batch(
                    &m_strm_root,
                    &batch_paths,
                    protect_subs,
                    clean_empty,
                    dry_run,
                ) {
                    gc_total += gc_list.len();
                }
            }
            (del_cnt, gc_total, samples, events)
        })
        .await
        .map_err(|e| anyhow!("清理失效 STRM 任务异常: {}", e))?;

    state.stats.strm_deleted += deleted_cnt;
    state.stats.meta_deleted_or_gc += gc_cnt;
    state.stats.sample_actions.extend(sample_actions);
    state.downstream_events.extend(del_events);
    if !dry_run {
        let actual_net_deletes = deleted_cnt.saturating_sub(state.stats.strm_created);
        coord
            .record_task_deletes(&task.id, actual_net_deletes)
            .await?;
    }
    Ok(None)
}

pub(super) async fn persist_full_sync_pending_approval(
    coord: &SyncCoordinator,
    task: &SyncTask,
    ctx: &FullSyncRunCtx<'_>,
    batch: PendingApprovalBatch,
    trigger_reason: crate::engine::CircuitBreakerReason,
    state: &mut FullSyncRunState,
) -> Result<()> {
    if !task.drive_id.is_empty() && !ctx.drive_lock_held {
        let lock = coord.lock_for_drive(&task.drive_id);
        let _guard = lock_mutex_cancellable(&lock, Some(ctx.task_ctrl)).await?;
        coord.db.save_pending_approval(&batch).await?;
    } else {
        coord.db.save_pending_approval(&batch).await?;
    }
    crate::metrics::record_circuit_breaker_trigger("full_sync", trigger_reason.as_str());
    state.stats.pending_approval_id = Some(batch.id);
    coord.emit_log("WARN", "DeleteGuard", &batch.reason);
    state.extra_broadcasts.push(PendingBroadcast {
        event_kind: "circuit_breaker".into(),
        title: "StrmFlow 全量同步删除阈值告警".into(),
        body: batch.reason.clone(),
    });
    Ok(())
}
