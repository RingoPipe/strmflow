use super::transfer::execute_upload_item;
use super::UploadTaskCtx;
use crate::job_control::JobControl;
use crate::metadata_transfer::{
    CancelOnDrop, MetaUploadItem, MetaUploadOptions, MetaUploadOutcome, MetaWritePool,
    MetadataTransferPipeline,
};
use crate::models::CloudNode;
use std::sync::Arc;
use tokio::sync::Semaphore;

type UploadItemResult = Option<(String, std::result::Result<CloudNode, String>)>;

fn handle_upload_join_result(
    join_res: std::result::Result<UploadItemResult, tokio::task::JoinError>,
    uploaded_items: &mut Vec<(String, CloudNode)>,
    errors: &mut Vec<(String, String)>,
) {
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

async fn drain_upload_results(
    join_set: &mut tokio::task::JoinSet<UploadItemResult>,
    effective_ctrl: &JobControl,
    batch_ctrl: &JobControl,
    was_cancelled: &mut bool,
    uploaded_items: &mut Vec<(String, CloudNode)>,
    errors: &mut Vec<(String, String)>,
) {
    while !join_set.is_empty() {
        let join_res = if *was_cancelled {
            join_set.join_next().await
        } else {
            tokio::select! {
                biased;
                _ = effective_ctrl.cancelled() => {
                    *was_cancelled = true;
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
        handle_upload_join_result(join_res, uploaded_items, errors);
    }
}

impl MetadataTransferPipeline {
    async fn persist_uploaded_nodes(&self, uploaded_items: &[(String, CloudNode)]) {
        let nodes: Vec<CloudNode> = uploaded_items
            .iter()
            .map(|(_, node)| node.clone())
            .collect();
        if let Err(err) = self
            .db
            .run_blocking_write(move |db| db.record_self_uploads_and_upsert_nodes(&nodes))
            .await
        {
            tracing::warn!(
                uploaded_count = uploaded_items.len(),
                error = %err,
                "Failed to persist uploaded metadata nodes to database"
            );
        }
    }

    pub async fn upload_batch(
        &self,
        items: Vec<MetaUploadItem>,
        write_pool: &MetaWritePool,
        opts: MetaUploadOptions,
    ) -> MetaUploadOutcome {
        let mut was_cancelled = false;

        if items.is_empty() {
            return MetaUploadOutcome {
                was_cancelled,
                uploaded_items: Vec::new(),
                errors: Vec::new(),
            };
        }

        let eff_conc = opts.concurrency.max(1).min(items.len());
        let sem = Arc::new(Semaphore::new(eff_conc));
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
        let shared_ctx = UploadTaskCtx {
            hub: self.gdrive.clone(),
            accounts: Arc::clone(&write_pool.accounts),
            pool_key: write_pool.pool_key.clone(),
            strategy: write_pool.strategy,
            cooldown_base_secs: write_pool.cooldown_base_secs,
            use_resumable: opts.use_resumable,
            ctrl: Arc::clone(&batch_ctrl),
        };
        let mut uploaded_items = Vec::new();
        let mut errors = Vec::new();
        let mut join_set = tokio::task::JoinSet::new();
        // Declare cancel_guard after join_set so dropping upload_batch cancels
        // batch_ctrl before JoinSet aborts spawned tasks.
        let mut cancel_guard = CancelOnDrop::new(Arc::clone(&batch_ctrl));

        for item in items {
            while let Some(join_res) = join_set.try_join_next() {
                handle_upload_join_result(join_res, &mut uploaded_items, &mut errors);
            }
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
                res = Arc::clone(&sem).acquire_owned() => match res {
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

        drain_upload_results(
            &mut join_set,
            effective_ctrl,
            &batch_ctrl,
            &mut was_cancelled,
            &mut uploaded_items,
            &mut errors,
        )
        .await;
        cancel_guard.disarm();

        if effective_ctrl.is_cancelled() {
            was_cancelled = true;
        }

        if opts.upsert_node_immediately && !uploaded_items.is_empty() {
            self.persist_uploaded_nodes(&uploaded_items).await;
        }

        MetaUploadOutcome {
            was_cancelled,
            uploaded_items,
            errors,
        }
    }
}
