use super::payload::{load_upload_bytes, UploadBytesOutcome};
use super::UploadTaskCtx;
use crate::gdrive::{MetadataUploadSpec, PoolCallCtx, ResumableUploadSpec};
use crate::metadata_transfer::MetaUploadItem;
use crate::models::CloudNode;

pub(super) async fn execute_upload_item(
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
