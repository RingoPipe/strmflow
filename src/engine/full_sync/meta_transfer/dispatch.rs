use super::plan::{
    build_meta_read_pool, compute_download_concurrency, plan_staged_downloads,
    resolve_stage_parent, to_pipeline_download_items,
};
use super::reporting::{
    build_progress_callback, build_rate_limit_callback, empty_batch_outcome, map_pipeline_outcome,
    report_initial_download_progress,
};
use super::types::{
    ConcurrentMetaDownloadReq, MetaDownloadBatchOutcome, PendingMetaDl, StagedMetaDownloadReq,
};
use crate::cloud_source::CloudSourceProvider;
use crate::engine::full_sync::meta_stage::{
    compact_meta_stage_dir_name, StageDirGuard, StagedMetaDownloadBatch, StagedMetaMove,
};
use crate::engine::SyncCoordinator;
use crate::job_control::JobControl;
use crate::metadata_transfer::{CancelOnDrop, MetaDownloadOptions, MetadataTransferPipeline};
use crate::models::{DownstreamChangeEvent, DriveRecord};
use std::path::PathBuf;
use std::sync::Arc;

async fn run_openlist_meta_downloads(
    coord: &SyncCoordinator,
    drive: &DriveRecord,
    pending_meta_dls: Vec<PendingMetaDl>,
    req: &ConcurrentMetaDownloadReq<'_>,
) -> MetaDownloadBatchOutcome {
    let total = pending_meta_dls.len();
    let provider = coord.openlist_provider();
    let mut downloaded = 0usize;
    let mut events: Vec<Option<DownstreamChangeEvent>> = vec![None; total];
    let mut errors: Vec<String> = Vec::new();
    let mut was_cancelled = false;

    for (idx, item) in pending_meta_dls.into_iter().enumerate() {
        if req.task_ctrl.is_some_and(|c| c.is_cancelled()) {
            was_cancelled = true;
            break;
        }
        let dl_res: anyhow::Result<()> = if item.use_local_mount
            && !item.local_mount_root.trim().is_empty()
        {
            let src = PathBuf::from(item.local_mount_root.trim())
                .join(item.rel_path.trim_start_matches('/'));
            let dst = item.dst.clone();
            let rel_for_err = item.rel_path.clone();
            let ctrl_bg = req.task_ctrl.cloned();
            tokio::task::spawn_blocking(move || {
                crate::path_utils::atomic_copy_file(&src, &dst, ctrl_bg.as_deref())
            })
            .await
            .map_err(|e| anyhow::anyhow!("本地挂载复制元数据任务异常 ({}): {}", rel_for_err, e))
            .and_then(|res| {
                res.map_err(|e| anyhow::anyhow!("本地挂载复制元数据失败 ({}): {}", rel_for_err, e))
            })
        } else {
            let raw_rel = if !item.full_cp.trim().is_empty() {
                item.full_cp.trim().trim_start_matches('/')
            } else {
                item.rel_path.trim().trim_start_matches('/')
            };
            let drive_prefix = drive.drive_name.trim().trim_matches('/');
            let remote_rel = if !drive_prefix.is_empty() {
                raw_rel
                    .strip_prefix(drive_prefix)
                    .and_then(|rest| rest.strip_prefix('/'))
                    .unwrap_or(raw_rel)
            } else {
                raw_rel
            };
            provider
                .download_file_to_path(drive, remote_rel, &item.dst, req.task_ctrl.cloned())
                .await
                .map(|_| ())
        };

        match dl_res {
            Ok(()) => {
                downloaded += 1;
                events[idx] = Some(DownstreamChangeEvent {
                    action: if item.is_overwrite {
                        "update_meta".into()
                    } else {
                        "create".into()
                    },
                    media_kind: "metadata".into(),
                    is_dir: false,
                    cloud_rel_path: item.full_cp,
                    local_path: item.dst.to_string_lossy().to_string(),
                    file_size: item.node.size,
                });
            }
            Err(e) => {
                if req.task_ctrl.is_some_and(|c| c.is_cancelled())
                    || e.to_string().contains("任务已取消")
                {
                    was_cancelled = true;
                    break;
                }
                errors.push(format!(
                    "OpenList 下载元数据 '{}' 失败: {}",
                    item.rel_path, e
                ));
            }
        }
        if let Some(jid) = req.job_id {
            coord.update_job_progress(
                jid,
                format!("正在下载 OpenList 元数据 ({}/{})", idx + 1, total),
                idx + 1,
                Some(total),
            );
        }
    }

    MetaDownloadBatchOutcome {
        was_cancelled,
        downloaded,
        events,
        errors,
    }
}

/// Shared bounded concurrent SA-pooled metadata download runner used by both
/// full sync and incremental sync (auto-adaptive streams, LocalMount limits,
/// dynamic 429 concurrency backoff, optional job progress and cancellation).
pub(in crate::engine::full_sync) async fn run_concurrent_meta_downloads(
    coord: &SyncCoordinator,
    pending_meta_dls: Vec<PendingMetaDl>,
    req: ConcurrentMetaDownloadReq<'_>,
) -> MetaDownloadBatchOutcome {
    if pending_meta_dls.is_empty() {
        return empty_batch_outcome();
    }

    if let Some(drive) = req.drive {
        if drive.is_openlist() {
            return run_openlist_meta_downloads(coord, drive, pending_meta_dls, &req).await;
        }
    } else if let Ok(Some(drive)) = coord.db.get_drive(req.drive_id).await {
        if drive.is_openlist() {
            return run_openlist_meta_downloads(coord, &drive, pending_meta_dls, &req).await;
        }
    }

    let conc_plan = compute_download_concurrency(&pending_meta_dls, &req);
    report_initial_download_progress(coord, req.job_id, &conc_plan);

    let items = to_pipeline_download_items(pending_meta_dls);
    let pipe_read_pool = build_meta_read_pool(req.read_pool);
    let on_progress = build_progress_callback(coord, req.job_id, &conc_plan);
    let on_rate_limit_backoff = Some(build_rate_limit_callback(coord));

    let pipeline = MetadataTransferPipeline::new(coord.gdrive.clone(), coord.db.clone());
    let outcome = pipeline
        .download_batch(
            items,
            &pipe_read_pool,
            MetaDownloadOptions {
                drive_id: req.drive_id.to_string(),
                concurrency: conc_plan.dl_conc,
                control: req.task_ctrl.cloned(),
                stream_to_path: true,
                local_mount_resolver: None,
                on_rate_limit_backoff,
                on_progress,
            },
        )
        .await;

    map_pipeline_outcome(outcome)
}

/// Downloads metadata files into a per-run same-filesystem staging directory outside
/// `strm_dir_locks` without mutating any final target paths on disk.
pub(in crate::engine::full_sync) async fn download_meta_to_stage(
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
    if req.task_ctrl.is_some_and(|c| c.is_cancelled()) {
        return StagedMetaDownloadBatch {
            stage_guard: None,
            orig_len,
            ready_moves: Vec::new(),
            errors: Vec::new(),
            was_cancelled: true,
        };
    }

    let stage_parent = resolve_stage_parent(req.stage_parent, &pending_meta_dls);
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

    let (staged_items, staged_meta) = plan_staged_downloads(pending_meta_dls, &stage_dir);

    let mut dl_outcome = run_concurrent_meta_downloads(
        coord,
        staged_items,
        ConcurrentMetaDownloadReq {
            drive_id: req.drive_id,
            drive: req.drive,
            read_pool: req.read_pool,
            num_threads: req.num_threads,
            meta_download_cap: req.meta_download_cap,
            job_id: req.job_id,
            task_ctrl: Some(&stage_ctrl),
        },
    )
    .await;

    let mut ready_moves: Vec<StagedMetaMove> = Vec::new();
    for (staged_idx, meta) in staged_meta.into_iter().enumerate() {
        if let Some(ev) = dl_outcome.events.get_mut(staged_idx).and_then(Option::take) {
            ready_moves.push(StagedMetaMove {
                orig_idx: meta.orig_idx,
                staged_path: meta.staged_path,
                final_dst: meta.final_dst,
                rel_path: meta.rel_path,
                require_existing_parent: meta.require_existing_parent,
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
