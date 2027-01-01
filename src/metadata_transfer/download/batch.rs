use super::feedback::record_download_feedback;
use super::helpers::{build_download_event, dedup_download_items};
use super::transfer::execute_download_item;
use super::DownloadTaskCtx;
use crate::job_control::JobControl;
use crate::metadata_transfer::{
    AdaptiveSlotLimiter, CancelOnDrop, MetaDownloadItem, MetaDownloadOptions, MetaDownloadOutcome,
    MetaReadPool, MetadataTransferPipeline,
};
use crate::models::DownstreamChangeEvent;
use std::sync::atomic::AtomicUsize;
use std::sync::Arc;

type DownloadJoinItem = Option<(usize, MetaDownloadItem, anyhow::Result<()>)>;

fn handle_download_join_result(
    join_res: std::result::Result<DownloadJoinItem, tokio::task::JoinError>,
    downloaded: &mut usize,
    events: &mut [Option<DownstreamChangeEvent>],
    succeeded_items: &mut Vec<(usize, MetaDownloadItem)>,
    errors: &mut Vec<(String, String)>,
) {
    match join_res {
        Ok(Some((idx, item, res))) => match res {
            Ok(()) => {
                *downloaded += 1;
                events[idx] = Some(build_download_event(&item));
                succeeded_items.push((idx, item));
            }
            Err(e) => errors.push((item.rel_path, e.to_string())),
        },
        Ok(None) => {}
        Err(join_err) if join_err.is_cancelled() => {}
        Err(join_err) => {
            crate::metrics::record_join_error("metadata_download", join_err, None);
        }
    }
}

impl MetadataTransferPipeline {
    pub async fn download_batch(
        &self,
        items: Vec<MetaDownloadItem>,
        read_pool: &MetaReadPool,
        opts: MetaDownloadOptions,
    ) -> MetaDownloadOutcome {
        let orig_len = items.len();
        let mut events: Vec<Option<DownstreamChangeEvent>> = vec![None; orig_len];
        let unique_dls = dedup_download_items(items);
        let dl_total = unique_dls.len();
        let mut errors: Vec<(String, String)> = Vec::new();
        let mut succeeded_items: Vec<(usize, MetaDownloadItem)> = Vec::new();
        let mut downloaded = 0usize;
        let mut was_cancelled = false;

        if dl_total == 0 {
            return MetaDownloadOutcome {
                was_cancelled,
                downloaded,
                events,
                succeeded_items,
                errors,
            };
        }

        let limiter = AdaptiveSlotLimiter::new(opts.concurrency.max(1).min(dl_total));
        let default_ctrl;
        let effective_ctrl: &JobControl = match opts.control.as_deref() {
            Some(ctrl) => ctrl,
            None => {
                default_ctrl = JobControl::new();
                &default_ctrl
            }
        };
        let batch_ctrl = Arc::new(JobControl::new());
        if let Some(ref parent) = opts.control {
            parent.link_child(&batch_ctrl);
        }
        let shared_ctx = DownloadTaskCtx {
            hub: self.gdrive.clone(),
            accounts: Arc::clone(&read_pool.accounts),
            pool_key: read_pool.pool_key.clone(),
            strategy: read_pool.strategy,
            cooldown_base_secs: read_pool.cooldown_base_secs,
            drive_id: opts.drive_id,
            done_cnt: Arc::new(AtomicUsize::new(0)),
            total: dl_total,
            ctrl: Arc::clone(&batch_ctrl),
            limiter: limiter.clone(),
            stream_to_path: opts.stream_to_path,
            local_mount_resolver: opts.local_mount_resolver,
            on_rate_limit_backoff: opts.on_rate_limit_backoff,
            on_progress: opts.on_progress,
        };
        let mut join_set = tokio::task::JoinSet::new();
        // Declare cancel_guard after join_set so dropping download_batch cancels
        // batch_ctrl (stopping blocking chunked copies) before aborting JoinSet tasks.
        let mut cancel_guard = CancelOnDrop::new(Arc::clone(&batch_ctrl));

        for (idx, item) in unique_dls {
            while let Some(join_res) = join_set.try_join_next() {
                handle_download_join_result(
                    join_res,
                    &mut downloaded,
                    &mut events,
                    &mut succeeded_items,
                    &mut errors,
                );
            }
            let Some(slot_guard) = limiter.acquire(effective_ctrl).await else {
                was_cancelled = true;
                break;
            };
            let ctx = shared_ctx.clone();
            join_set.spawn(async move {
                let _slot_guard = slot_guard;
                if ctx.ctrl.is_cancelled() {
                    return None;
                }
                let res = execute_download_item(&ctx, &item).await;
                if ctx.ctrl.is_cancelled() && res.is_err() {
                    return None;
                }
                record_download_feedback(&ctx, item.use_local_mount, &res);
                Some((idx, item, res))
            });
        }

        if was_cancelled {
            batch_ctrl.cancel();
            join_set.abort_all();
        }

        while !join_set.is_empty() {
            let join_res = if was_cancelled {
                join_set.join_next().await
            } else {
                tokio::select! {
                    biased;
                    _ = effective_ctrl.cancelled() => {
                        was_cancelled = true;
                        batch_ctrl.cancel();
                        join_set.abort_all();
                        continue;
                    }
                    res = join_set.join_next() => res,
                }
            };
            let Some(join_res) = join_res else {
                break;
            };
            handle_download_join_result(
                join_res,
                &mut downloaded,
                &mut events,
                &mut succeeded_items,
                &mut errors,
            );
        }
        cancel_guard.disarm();
        succeeded_items.sort_by_key(|(idx, _)| *idx);

        if effective_ctrl.is_cancelled() {
            was_cancelled = true;
        }

        MetaDownloadOutcome {
            was_cancelled,
            downloaded,
            events,
            succeeded_items,
            errors,
        }
    }
}
