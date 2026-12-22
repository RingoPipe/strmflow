use super::meta_stage::{
    compact_meta_stage_dir_name, move_staged_file, StageDirGuard, StagedMetaDownloadBatch,
    StagedMetaMove, StagedMoveOutcome,
};
use crate::engine::pool::ResolvedReadPool;
use crate::engine::SyncCoordinator;
use crate::job_control::JobControl;
use crate::metadata_transfer::{
    CancelOnDrop, MetaDownloadItem, MetaDownloadOptions, MetaReadPool, MetadataTransferPipeline,
};
use crate::models::{CloudNode, DownstreamChangeEvent};
use anyhow::{anyhow, Result};
use std::collections::HashSet;
use std::path::{Path, PathBuf};
use std::sync::Arc;

pub(in crate::engine) struct StagedMetaDownloadReq<'a> {
    pub(in crate::engine) stage_parent: &'a Path,
    pub(in crate::engine) lock_roots: Option<&'a [PathBuf]>,
    pub(in crate::engine) drive_id: &'a str,
    pub(in crate::engine) read_pool: &'a ResolvedReadPool,
    pub(in crate::engine) num_threads: usize,
    pub(in crate::engine) meta_download_cap: usize,
    pub(in crate::engine) job_id: Option<&'a str>,
    pub(in crate::engine) task_ctrl: Option<&'a Arc<JobControl>>,
}

pub(in crate::engine) struct PendingMetaDl {
    pub(in crate::engine) node: CloudNode,
    pub(in crate::engine) full_cp: String,
    pub(in crate::engine) rel_path: String,
    pub(in crate::engine) dst: PathBuf,
    pub(in crate::engine) local_mount_root: String,
    pub(in crate::engine) use_local_mount: bool,
    pub(in crate::engine) is_overwrite: bool,
    pub(in crate::engine) require_existing_parent: bool,
}

pub(in crate::engine) struct MetaDownloadBatchOutcome {
    pub(in crate::engine) was_cancelled: bool,
    pub(in crate::engine) downloaded: usize,
    pub(in crate::engine) events: Vec<Option<DownstreamChangeEvent>>,
    pub(in crate::engine) errors: Vec<String>,
}

pub(super) struct ConcurrentMetaDownloadReq<'a> {
    pub(super) drive_id: &'a str,
    pub(super) read_pool: &'a ResolvedReadPool,
    pub(super) num_threads: usize,
    pub(super) meta_download_cap: usize,
    pub(super) job_id: Option<&'a str>,
    pub(super) task_ctrl: Option<&'a Arc<JobControl>>,
}

/// Shared bounded concurrent SA-pooled metadata download runner used by both
/// full sync and incremental sync (auto-adaptive streams, LocalMount limits,
/// dynamic 429 concurrency backoff, optional job progress and cancellation).
pub(super) async fn run_concurrent_meta_downloads(
    coord: &SyncCoordinator,
    pending_meta_dls: Vec<PendingMetaDl>,
    req: ConcurrentMetaDownloadReq<'_>,
) -> MetaDownloadBatchOutcome {
    if pending_meta_dls.is_empty() {
        return MetaDownloadBatchOutcome {
            was_cancelled: false,
            downloaded: 0,
            events: Vec::new(),
            errors: Vec::new(),
        };
    }

    let unique_count = pending_meta_dls
        .iter()
        .map(|i| &i.dst)
        .collect::<HashSet<_>>()
        .len();
    let all_local_mount = pending_meta_dls.iter().all(|i| i.use_local_mount);
    let read_projects = crate::gdrive::count_distinct_projects(&req.read_pool.accounts);
    let is_auto_conc = req.num_threads == 0;
    let dl_conc = SyncCoordinator::resolve_meta_download_streams(
        req.num_threads,
        req.read_pool.accounts.len(),
        read_projects,
        req.meta_download_cap,
        all_local_mount,
        unique_count,
    );
    let mode_tag = if is_auto_conc { "自动" } else { "手动" };
    let acct_n = req.read_pool.accounts.len();
    if let Some(jid) = req.job_id {
        coord.update_job_progress(
            jid,
            format!(
                "正在拉取元数据 0/{}（{} {} 流 · 载体 {} 号）",
                unique_count, mode_tag, dl_conc, acct_n
            ),
            0,
            Some(unique_count),
        );
    }

    let items: Vec<MetaDownloadItem> = pending_meta_dls
        .into_iter()
        .map(|item| {
            let dst_display = item.dst.to_string_lossy().to_string();
            MetaDownloadItem {
                node: item.node,
                full_cp: item.full_cp,
                rel_path: item.rel_path,
                dst: item.dst,
                dst_display,
                local_mount_root: item.local_mount_root,
                use_local_mount: item.use_local_mount,
                is_overwrite: item.is_overwrite,
            }
        })
        .collect();

    let pipe_read_pool = MetaReadPool {
        accounts: req.read_pool.accounts.clone(),
        pool_key: req.read_pool.pool_key.clone(),
        strategy: req.read_pool.strategy,
        cooldown_base_secs: req.read_pool.cooldown_base_secs,
    };
    let coord_rl = coord.clone();
    let on_progress = req.job_id.map(|jid| {
        let coord_p = coord.clone();
        let jid_owned = jid.to_string();
        Arc::new(move |done: usize, total: usize, cur_c: usize| {
            if done.is_multiple_of(10) || done == total {
                coord_p.update_job_progress(
                    &jid_owned,
                    format!(
                        "正在并发拉取元数据 {}/{}（{} {} 并发 · {} 账号）",
                        done, total, mode_tag, cur_c, acct_n
                    ),
                    done,
                    Some(total),
                );
            }
        }) as Arc<dyn Fn(usize, usize, usize) + Send + Sync>
    });

    let pipeline = MetadataTransferPipeline::new(coord.gdrive.clone(), coord.db.clone());
    let outcome = pipeline
        .download_batch(
            items,
            &pipe_read_pool,
            MetaDownloadOptions {
                drive_id: req.drive_id.to_string(),
                concurrency: dl_conc,
                control: req.task_ctrl.cloned(),
                stream_to_path: true,
                local_mount_resolver: None,
                on_rate_limit_backoff: Some(Arc::new(move |prev, next| {
                    coord_rl.emit_log(
                        "WARN",
                        "SyncMeta",
                        format!(
                            "元数据并发拉取检测到连续 429 限流，本轮自动降速：{} → {} 并发",
                            prev, next
                        ),
                    );
                })),
                on_progress,
            },
        )
        .await;

    MetaDownloadBatchOutcome {
        was_cancelled: outcome.was_cancelled,
        downloaded: outcome.downloaded,
        events: outcome.events,
        errors: outcome
            .errors
            .into_iter()
            .map(|(rel, err)| format!("{}: {}", rel, err))
            .collect(),
    }
}

/// Snapshots whether each pending download's target parent directory exists while
/// `strm_dir_locks` is held so staged commits will not recreate folders deleted concurrently
/// during unlocked network transfers.
pub(super) async fn snapshot_pending_meta_dl_parents(
    pending_meta_dls: &mut [PendingMetaDl],
) -> Result<()> {
    if pending_meta_dls.is_empty() {
        return Ok(());
    }
    let parents: Vec<Option<PathBuf>> = pending_meta_dls
        .iter()
        .map(|item| item.dst.parent().map(Path::to_path_buf))
        .collect();
    let existing_flags = tokio::task::spawn_blocking(move || {
        parents
            .into_iter()
            .map(|parent_opt| {
                parent_opt.is_some_and(|p| crate::path_utils::to_windows_io_path(&p).is_dir())
            })
            .collect::<Vec<bool>>()
    })
    .await
    .map_err(|e| anyhow!("检查元数据父目录状态任务异常: {}", e))?;
    for (item, exists) in pending_meta_dls.iter_mut().zip(existing_flags) {
        item.require_existing_parent = exists;
    }
    Ok(())
}

/// Downloads metadata files into a per-run same-filesystem staging directory outside
/// `strm_dir_locks` without mutating any final target paths on disk.
pub(super) async fn download_meta_to_stage(
    coord: &SyncCoordinator,
    pending_meta_dls: Vec<PendingMetaDl>,
    req: StagedMetaDownloadReq<'_>,
) -> StagedMetaDownloadBatch {
    let orig_len = pending_meta_dls.len();
    if orig_len == 0 {
        return StagedMetaDownloadBatch {
            stage_guard: None,
            orig_len: 0,
            ready_moves: Vec::new(),
            errors: Vec::new(),
            was_cancelled: false,
        };
    }

    let stage_parent = if !req.stage_parent.as_os_str().is_empty() {
        req.stage_parent.to_path_buf()
    } else {
        pending_meta_dls
            .first()
            .and_then(|item| item.dst.parent().map(Path::to_path_buf))
            .unwrap_or_else(std::env::temp_dir)
    };
    let stage_dir = stage_parent.join(compact_meta_stage_dir_name());
    if let Err(e) = crate::path_utils::create_dir_all_inheriting_perms_async(&stage_dir).await {
        return StagedMetaDownloadBatch {
            stage_guard: None,
            orig_len,
            ready_moves: Vec::new(),
            errors: vec![format!("创建元数据暂存目录失败: {}", e)],
            was_cancelled: false,
        };
    }
    let stage_guard = StageDirGuard::new(stage_dir.clone());
    let stage_ctrl = Arc::new(JobControl::new());
    if let Some(parent) = req.task_ctrl {
        parent.link_child(&stage_ctrl);
    }
    // Declare stage_cancel_guard after stage_guard so early drop cancels
    // stage_ctrl before StageDirGuard::drop runs.
    let mut stage_cancel_guard = CancelOnDrop::new(Arc::clone(&stage_ctrl));

    let mut seen_dsts: HashSet<PathBuf> = HashSet::with_capacity(orig_len);
    let mut staged_items: Vec<PendingMetaDl> = Vec::with_capacity(orig_len);
    let mut staged_meta: Vec<(usize, PathBuf, PathBuf, String, bool)> =
        Vec::with_capacity(orig_len);
    for (orig_idx, mut item) in pending_meta_dls.into_iter().enumerate() {
        if !seen_dsts.insert(item.dst.clone()) {
            continue;
        }
        let final_dst = item.dst;
        let staged_path = stage_dir.join(format!("{:06}.stage", orig_idx));
        let rel_path = item.rel_path.clone();
        let require_existing_parent = item.require_existing_parent;
        item.dst = staged_path.clone();
        staged_items.push(item);
        staged_meta.push((
            orig_idx,
            staged_path,
            final_dst,
            rel_path,
            require_existing_parent,
        ));
    }

    let mut dl_outcome = run_concurrent_meta_downloads(
        coord,
        staged_items,
        ConcurrentMetaDownloadReq {
            drive_id: req.drive_id,
            read_pool: req.read_pool,
            num_threads: req.num_threads,
            meta_download_cap: req.meta_download_cap,
            job_id: req.job_id,
            task_ctrl: Some(&stage_ctrl),
        },
    )
    .await;

    let mut ready_moves: Vec<StagedMetaMove> = Vec::new();
    for (staged_idx, (orig_idx, staged_path, final_dst, rel_path, require_existing_parent)) in
        staged_meta.into_iter().enumerate()
    {
        if let Some(ev) = dl_outcome
            .events
            .get_mut(staged_idx)
            .and_then(|slot| slot.take())
        {
            ready_moves.push(StagedMetaMove {
                orig_idx,
                staged_path,
                final_dst,
                rel_path,
                require_existing_parent,
                event: ev,
            });
        }
    }

    stage_cancel_guard.disarm();

    StagedMetaDownloadBatch {
        stage_guard: Some(stage_guard),
        orig_len,
        ready_moves,
        errors: dl_outcome.errors,
        was_cancelled: dl_outcome.was_cancelled,
    }
}

/// Moves previously staged metadata files into their final target paths and cleans up the
/// staging directory. Caller should hold `strm_dir_locks` when applicable.
pub(super) async fn commit_staged_meta_downloads(
    mut batch: StagedMetaDownloadBatch,
    ctrl: Option<&JobControl>,
) -> MetaDownloadBatchOutcome {
    let mut final_events: Vec<Option<DownstreamChangeEvent>> = vec![None; batch.orig_len];
    let mut moved_count = 0usize;
    let mut errors = std::mem::take(&mut batch.errors);
    let mut was_cancelled = batch.was_cancelled;
    let ready_moves = std::mem::take(&mut batch.ready_moves);

    // Declare cancel_guard after `batch` so dropping this future cancels in-flight
    // cross-device fallback copies before `batch`'s StageDirGuard::drop runs.
    let (move_ctrl, mut cancel_guard) = match ctrl {
        Some(parent) => {
            let child = Arc::new(JobControl::new());
            parent.link_child(&child);
            let guard = CancelOnDrop::new(Arc::clone(&child));
            (Some(child), Some(guard))
        }
        None => (None, None),
    };

    if !ready_moves.is_empty() {
        let move_ctrl_blocking = move_ctrl.clone();
        let move_results = tokio::task::spawn_blocking(move || {
            ready_moves
                .into_iter()
                .map(|mut mv| {
                    let res = move_staged_file(
                        &mv.staged_path,
                        &mv.final_dst,
                        mv.require_existing_parent,
                        move_ctrl_blocking.as_deref(),
                    );
                    mv.event.local_path = mv.final_dst.to_string_lossy().to_string();
                    (mv.orig_idx, mv.rel_path, mv.final_dst, mv.event, res)
                })
                .collect::<Vec<_>>()
        })
        .await;
        match move_results {
            Ok(results) => {
                for (orig_idx, rel_path, final_dst, ev, res) in results {
                    match res {
                        Ok(StagedMoveOutcome::Moved) => {
                            moved_count += 1;
                            final_events[orig_idx] = Some(ev);
                        }
                        Ok(StagedMoveOutcome::SkippedDeletedParent) => {
                            tracing::info!(
                                dst = %final_dst.display(),
                                rel_path = %rel_path,
                                "Skipped committing staged metadata because target parent directory was deleted concurrently"
                            );
                        }
                        Err(e) => {
                            if move_ctrl.as_ref().is_some_and(|c| c.is_cancelled()) {
                                was_cancelled = true;
                            } else {
                                errors.push(format!("{}: {}", rel_path, e));
                            }
                        }
                    }
                }
            }
            Err(e) => {
                errors.push(format!("元数据暂存落盘任务异常: {}", e));
            }
        }
    }

    if let Some(guard) = cancel_guard.as_mut() {
        guard.disarm();
    }
    batch.cleanup_async().await;

    MetaDownloadBatchOutcome {
        was_cancelled,
        downloaded: moved_count,
        events: final_events,
        errors,
    }
}

/// Downloads metadata files into a per-run same-filesystem staging directory outside
/// `strm_dir_locks`, then briefly re-acquires `strm_dir_locks` (when `req.lock_roots` is
/// provided) to atomically rename staged files into their final target paths and removes the
/// staging directory on completion, error, or cancellation.
pub(super) async fn run_staged_meta_downloads(
    coord: &SyncCoordinator,
    pending_meta_dls: Vec<PendingMetaDl>,
    req: StagedMetaDownloadReq<'_>,
) -> MetaDownloadBatchOutcome {
    if pending_meta_dls.is_empty() {
        return MetaDownloadBatchOutcome {
            was_cancelled: false,
            downloaded: 0,
            events: Vec::new(),
            errors: Vec::new(),
        };
    }

    let lock_roots = req.lock_roots;
    let stage_ctrl = Arc::new(JobControl::new());
    if let Some(parent) = req.task_ctrl {
        parent.link_child(&stage_ctrl);
    }
    let stage_req = StagedMetaDownloadReq {
        task_ctrl: Some(&stage_ctrl),
        ..req
    };
    let mut batch = download_meta_to_stage(coord, pending_meta_dls, stage_req).await;

    if batch.ready_moves.is_empty() {
        let orig_len = batch.orig_len;
        let errors = std::mem::take(&mut batch.errors);
        let was_cancelled = batch.was_cancelled;
        batch.cleanup_async().await;
        return MetaDownloadBatchOutcome {
            was_cancelled,
            downloaded: 0,
            events: vec![None; orig_len],
            errors,
        };
    }

    if stage_ctrl.is_cancelled() {
        let orig_len = batch.orig_len;
        let errors = std::mem::take(&mut batch.errors);
        batch.cleanup_async().await;
        return MetaDownloadBatchOutcome {
            was_cancelled: true,
            downloaded: 0,
            events: vec![None; orig_len],
            errors,
        };
    }

    let reacquire_res = match lock_roots {
        Some(roots) if !roots.is_empty() => coord
            .lock_for_strm_dirs_cancellable(roots, Some(stage_ctrl.as_ref()))
            .await
            .map(Some),
        _ => Ok(None),
    };
    match reacquire_res {
        Ok(_fs_guard) => commit_staged_meta_downloads(batch, Some(stage_ctrl.as_ref())).await,
        Err(_) => {
            let orig_len = batch.orig_len;
            let errors = std::mem::take(&mut batch.errors);
            batch.cleanup_async().await;
            MetaDownloadBatchOutcome {
                was_cancelled: true,
                downloaded: 0,
                events: vec![None; orig_len],
                errors,
            }
        }
    }
}
