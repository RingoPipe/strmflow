use super::{
    CancelOnDrop, MetaUploadItem, MetaUploadOptions, MetaUploadOutcome, MetaWritePool,
    MetadataTransferPipeline,
};
use crate::gdrive::{GoogleDriveHub, MetadataUploadSpec, PoolCallCtx, ResumableUploadSpec};
use crate::job_control::JobControl;
use crate::models::{CloudNode, GoogleAccount, PoolScheduleStrategy};
use std::sync::Arc;
use tokio::sync::Semaphore;

#[derive(Clone)]
struct UploadTaskCtx {
    hub: GoogleDriveHub,
    accounts: Arc<Vec<GoogleAccount>>,
    pool_key: String,
    strategy: PoolScheduleStrategy,
    cooldown_base_secs: u64,
    use_resumable: bool,
    ctrl: Arc<JobControl>,
}

enum UploadBytesOutcome {
    Bytes(Vec<u8>),
    Cancelled,
    Error(String),
}

async fn load_upload_bytes(item: &mut MetaUploadItem, ctrl: &JobControl) -> UploadBytesOutcome {
    if let Some(bytes) = item.preloaded_bytes.take() {
        return UploadBytesOutcome::Bytes(bytes);
    }
    let src_path = item.src.clone();
    match tokio::task::spawn_blocking(move || {
        std::fs::read(crate::path_utils::to_windows_io_path(&src_path))
    })
    .await
    {
        Ok(Ok(bytes)) => UploadBytesOutcome::Bytes(bytes),
        Ok(Err(e)) => {
            if ctrl.is_cancelled() {
                UploadBytesOutcome::Cancelled
            } else {
                UploadBytesOutcome::Error(e.to_string())
            }
        }
        Err(e) => {
            if ctrl.is_cancelled() {
                UploadBytesOutcome::Cancelled
            } else {
                UploadBytesOutcome::Error(format!("读取元数据文件任务异常: {}", e))
            }
        }
    }
}

async fn execute_upload_item(
    ctx: &UploadTaskCtx,
    mut item: MetaUploadItem,
) -> Option<(String, std::result::Result<CloudNode, String>)> {
    if ctx.ctrl.is_cancelled() {
        return None;
    }
    let pool_ctx = PoolCallCtx {
        candidates: &ctx.accounts,
        pool_key: &ctx.pool_key,
        strategy: ctx.strategy,
        cooldown_base_secs: ctx.cooldown_base_secs,
    };
    let upload_res = if ctx.use_resumable {
        ctx.hub
            .pool()
            .upload_file_resumable_pooled_controlled(
                pool_ctx,
                ResumableUploadSpec {
                    drive_id: &item.drive_id,
                    parent_id: &item.parent_id,
                    existing_file_id: item.existing_file_id.as_deref(),
                    file_name: &item.file_name,
                    source_path: &item.src,
                    control: Some(ctx.ctrl.as_ref()),
                },
            )
            .await
    } else {
        let bytes = match load_upload_bytes(&mut item, &ctx.ctrl).await {
            UploadBytesOutcome::Bytes(bytes) => bytes,
            UploadBytesOutcome::Cancelled => return None,
            UploadBytesOutcome::Error(err) => return Some((item.rel_path, Err(err))),
        };
        if ctx.ctrl.is_cancelled() {
            return None;
        }
        ctx.hub
            .pool()
            .upload_metadata_file_pooled_controlled(
                pool_ctx,
                MetadataUploadSpec {
                    drive_id: &item.drive_id,
                    parent_id: &item.parent_id,
                    existing_file_id: item.existing_file_id.as_deref(),
                    file_name: &item.file_name,
                    content: &bytes,
                    control: Some(ctx.ctrl.as_ref()),
                },
            )
            .await
    };

    if ctx.ctrl.is_cancelled() && upload_res.is_err() {
        return None;
    }
    match upload_res {
        Ok(up_node) => Some((item.rel_path, Ok(up_node))),
        Err(e) => Some((item.rel_path, Err(e.to_string()))),
    }
}

impl MetadataTransferPipeline {
    pub async fn upload_batch(
        &self,
        items: Vec<MetaUploadItem>,
        write_pool: &MetaWritePool,
        opts: MetaUploadOptions,
    ) -> MetaUploadOutcome {
        let mut uploaded_items = Vec::new();
        let mut errors = Vec::new();
        let mut was_cancelled = false;

        if items.is_empty() {
            return MetaUploadOutcome {
                was_cancelled,
                uploaded_items,
                errors,
            };
        }

        let eff_conc = opts.concurrency.max(1).min(items.len());
        let sem = Arc::new(Semaphore::new(eff_conc));
        let default_ctrl = opts.control.is_none().then(JobControl::new);
        let effective_ctrl: &JobControl = opts
            .control
            .as_deref()
            .unwrap_or_else(|| default_ctrl.as_ref().unwrap());
        let batch_ctrl = Arc::new(JobControl::new());
        if let Some(ref parent) = opts.control {
            parent.link_child(&batch_ctrl);
        }
        let shared_ctx = UploadTaskCtx {
            hub: self.gdrive.clone(),
            accounts: write_pool.accounts.clone(),
            pool_key: write_pool.pool_key.clone(),
            strategy: write_pool.strategy,
            cooldown_base_secs: write_pool.cooldown_base_secs,
            use_resumable: opts.use_resumable,
            ctrl: Arc::clone(&batch_ctrl),
        };
        let mut join_set = tokio::task::JoinSet::new();
        // Declare cancel_guard after join_set so dropping upload_batch cancels
        // batch_ctrl before JoinSet aborts spawned tasks.
        let mut cancel_guard = CancelOnDrop::new(Arc::clone(&batch_ctrl));

        for item in items {
            if effective_ctrl.wait_if_paused_or_cancelled().await {
                was_cancelled = true;
                break;
            }
            let permit = tokio::select! {
                biased;
                _ = effective_ctrl.cancelled() => {
                    was_cancelled = true;
                    break;
                }
                res = sem.clone().acquire_owned() => match res {
                    Ok(permit) => permit,
                    Err(_) => break,
                },
            };
            if effective_ctrl.wait_if_paused_or_cancelled().await {
                was_cancelled = true;
                drop(permit);
                break;
            }
            let ctx = shared_ctx.clone();
            join_set.spawn(async move {
                let _permit = permit;
                execute_upload_item(&ctx, item).await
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
            match join_res {
                Ok(Some((rel_path, res))) => match res {
                    Ok(node) => uploaded_items.push((rel_path, node)),
                    Err(err) => errors.push((rel_path, err)),
                },
                Ok(None) => {}
                Err(join_err) if join_err.is_cancelled() => {}
                Err(join_err) => {
                    crate::metrics::record_join_error("metadata_upload", join_err, None);
                }
            }
        }
        cancel_guard.disarm();

        if effective_ctrl.is_cancelled() {
            was_cancelled = true;
        }

        if opts.upsert_node_immediately && !uploaded_items.is_empty() {
            let nodes: Vec<CloudNode> = uploaded_items
                .iter()
                .map(|(_, node)| node.clone())
                .collect();
            let _ = self
                .db
                .run_blocking_write(move |db| db.record_self_uploads_and_upsert_nodes(&nodes))
                .await;
        }

        MetaUploadOutcome {
            was_cancelled,
            uploaded_items,
            errors,
        }
    }
}
