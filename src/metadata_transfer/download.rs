use super::{
    atomic_copy_file, atomic_write_file, AdaptiveSlotLimiter, CancelOnDrop, DownloadProgressCb,
    LocalMountResolver, MetaDownloadItem, MetaDownloadOptions, MetaDownloadOutcome, MetaReadPool,
    MetadataTransferPipeline, RateLimitBackoffCb,
};
use crate::gdrive::{GoogleDriveHub, PoolCallCtx, PoolErrorKind};
use crate::job_control::JobControl;
use crate::models::{DownstreamChangeEvent, GoogleAccount, PoolScheduleStrategy};
use crate::path_confinement::join_rel_path;
use anyhow::{anyhow, Result};
use std::collections::HashSet;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::Arc;

#[derive(Clone)]
struct DownloadTaskCtx {
    hub: GoogleDriveHub,
    accounts: Arc<Vec<GoogleAccount>>,
    pool_key: String,
    strategy: PoolScheduleStrategy,
    cooldown_base_secs: u64,
    drive_id: String,
    done_cnt: Arc<AtomicUsize>,
    total: usize,
    ctrl: Arc<JobControl>,
    limiter: AdaptiveSlotLimiter,
    stream_to_path: bool,
    local_mount_resolver: Option<LocalMountResolver>,
    on_rate_limit_backoff: Option<RateLimitBackoffCb>,
    on_progress: Option<DownloadProgressCb>,
}

fn dedup_download_items(items: Vec<MetaDownloadItem>) -> Vec<(usize, MetaDownloadItem)> {
    let mut seen_dsts: HashSet<PathBuf> = HashSet::with_capacity(items.len());
    items
        .into_iter()
        .enumerate()
        .filter(|(_, item)| seen_dsts.insert(item.dst.clone()))
        .collect()
}

async fn copy_from_local_mount(
    item: &MetaDownloadItem,
    local_mount_resolver: Option<LocalMountResolver>,
    ctrl: Arc<JobControl>,
) -> Result<()> {
    let local_mount_root = item.local_mount_root.clone();
    let rel_path = item.rel_path.clone();
    let dst = item.dst.clone();
    tokio::task::spawn_blocking(move || -> Result<()> {
        let raw_src = join_rel_path(Path::new(&local_mount_root), &rel_path)?;
        let src = match local_mount_resolver {
            Some(ref resolver) => resolver(&raw_src)?,
            None => raw_src,
        };
        atomic_copy_file(&src, &dst, Some(ctrl.as_ref()))
    })
    .await
    .map_err(|e| anyhow!("元数据本地复制任务异常: {}", e))?
}

async fn download_from_pool(ctx: &DownloadTaskCtx, item: &MetaDownloadItem) -> Result<()> {
    let pool_ctx = PoolCallCtx {
        candidates: &ctx.accounts,
        pool_key: &ctx.pool_key,
        strategy: ctx.strategy,
        cooldown_base_secs: ctx.cooldown_base_secs,
    };
    if ctx.stream_to_path {
        ctx.hub
            .pool()
            .download_file_to_path_pooled_controlled(
                pool_ctx,
                &ctx.drive_id,
                &item.node.id,
                &item.dst,
                Some(ctx.ctrl.as_ref()),
            )
            .await?;
        Ok(())
    } else {
        let bytes = ctx
            .hub
            .pool()
            .download_file_bytes_pooled_controlled(
                pool_ctx,
                &ctx.drive_id,
                &item.node.id,
                Some(ctx.ctrl.as_ref()),
            )
            .await?;
        if ctx.ctrl.is_cancelled() {
            return Err(anyhow!("任务已取消"));
        }
        let dst = item.dst.clone();
        tokio::task::spawn_blocking(move || -> Result<()> { atomic_write_file(&dst, &bytes) })
            .await
            .map_err(|e| anyhow!("元数据本地写入任务异常: {}", e))?
    }
}

async fn execute_download_item(ctx: &DownloadTaskCtx, item: &MetaDownloadItem) -> Result<()> {
    if item.use_local_mount {
        copy_from_local_mount(
            item,
            ctx.local_mount_resolver.clone(),
            Arc::clone(&ctx.ctrl),
        )
        .await
    } else {
        download_from_pool(ctx, item).await
    }
}

fn record_download_feedback(ctx: &DownloadTaskCtx, use_local_mount: bool, res: &Result<()>) {
    match res {
        Ok(()) => {
            ctx.limiter.record_success();
        }
        Err(e) => {
            if !use_local_mount
                && crate::gdrive::classify_error(&e.to_string()) == PoolErrorKind::RateLimited
            {
                if let Some((prev, next)) = ctx.limiter.record_rate_limit() {
                    if let Some(ref cb) = ctx.on_rate_limit_backoff {
                        cb(prev, next);
                    }
                }
            }
        }
    }

    let done = ctx.done_cnt.fetch_add(1, Ordering::Relaxed) + 1;
    if let Some(ref cb) = ctx.on_progress {
        cb(done, ctx.total, ctx.limiter.current_cap());
    }
}

fn build_download_event(item: &MetaDownloadItem) -> DownstreamChangeEvent {
    DownstreamChangeEvent {
        action: if item.is_overwrite {
            "update_meta".into()
        } else {
            "create".into()
        },
        media_kind: "metadata".into(),
        is_dir: false,
        cloud_rel_path: item.full_cp.clone(),
        local_path: item.dst.to_string_lossy().to_string(),
        file_size: item.node.size,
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
        let default_ctrl = opts.control.is_none().then(JobControl::new);
        let effective_ctrl: &JobControl = opts
            .control
            .as_deref()
            .unwrap_or_else(|| default_ctrl.as_ref().unwrap());
        let batch_ctrl = Arc::new(JobControl::new());
        if let Some(ref parent) = opts.control {
            parent.link_child(&batch_ctrl);
        }
        let shared_ctx = DownloadTaskCtx {
            hub: self.gdrive.clone(),
            accounts: read_pool.accounts.clone(),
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

        while let Some(join_res) = join_set.join_next().await {
            match join_res {
                Ok(Some((idx, item, res))) => match res {
                    Ok(()) => {
                        downloaded += 1;
                        events[idx] = Some(build_download_event(&item));
                        succeeded_items.push((idx, item));
                    }
                    Err(e) => errors.push((item.rel_path, e.to_string())),
                },
                Ok(None) => {}
                Err(join_err) => {
                    crate::metrics::record_join_error("metadata_download", join_err, None);
                }
            }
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
