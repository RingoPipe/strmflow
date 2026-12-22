use super::super::super::types::FmSyncSelectedResp;
use super::shutdown::TransferShutdownGuard;
use super::SyncTransferContext;
use crate::engine::SyncCoordinator;
use crate::metadata_transfer::{MetaUploadItem, MetaUploadOptions, MetaWritePool};
use crate::models::CloudNode;

pub(in super::super) async fn run_pooled_meta_uploads(
    ctx: &SyncTransferContext<'_>,
    write_pool: &MetaWritePool,
    pending_ups: Vec<MetaUploadItem>,
    out: &mut FmSyncSelectedResp,
) -> Vec<CloudNode> {
    if write_pool.accounts.is_empty() {
        for item in pending_ups {
            out.failed += 1;
            out.errors.push(format!(
                "回传 {}: 无可用可写账号（请检查只读锁或共享盘写权限）",
                item.rel_path
            ));
        }
        return Vec::new();
    }
    let up_conc = SyncCoordinator::resolve_meta_upload_streams(
        ctx.base_task.meta_upload_streams,
        write_pool.accounts.len(),
        ctx.base_task.meta_upload_cap,
        pending_ups.len(),
    );
    let shutdown_guard = TransferShutdownGuard::new(ctx.coord);
    let up_outcome = ctx
        .pipeline
        .upload_batch(
            pending_ups,
            write_pool,
            MetaUploadOptions {
                concurrency: up_conc,
                use_resumable: true,
                upsert_node_immediately: false,
                control: Some(shutdown_guard.control_arc()),
            },
        )
        .await;
    let mut uploaded_nodes = Vec::with_capacity(up_outcome.uploaded_items.len());
    for (rel, node) in up_outcome.uploaded_items {
        out.meta_uploaded += 1;
        out.succeeded += 1;
        if out.messages.len() < 150 {
            out.messages.push(format!("[↑回传元数据] {}", rel));
        }
        uploaded_nodes.push(node);
    }
    for (rel, err) in up_outcome.errors {
        out.failed += 1;
        out.errors.push(format!("{} 回传: {}", rel, err));
    }
    uploaded_nodes
}
