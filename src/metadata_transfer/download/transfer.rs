use super::DownloadTaskCtx;
use crate::gdrive::PoolCallCtx;
use crate::job_control::JobControl;
use crate::metadata_transfer::{
    atomic_copy_file, atomic_write_file, LocalMountResolver, MetaDownloadItem,
};
use crate::path_confinement::join_rel_path;
use anyhow::{anyhow, Result};
use std::path::Path;
use std::sync::Arc;

async fn copy_from_local_mount(
    item: &MetaDownloadItem,
    local_mount_resolver: Option<LocalMountResolver>,
    ctrl: Arc<JobControl>,
) -> Result<()> {
    let local_mount_root = item.local_mount_root.clone();
    let rel_path = item.rel_path.clone();
    let dst = item.dst.clone();
    tokio::task::spawn_blocking(move || -> Result<()> {
        if ctrl.is_cancelled() {
            return Err(anyhow!("任务已取消"));
        }
        let raw_src = join_rel_path(Path::new(&local_mount_root), &rel_path)?;
        let src = match local_mount_resolver {
            Some(ref resolver) => resolver(&raw_src)?,
            None => raw_src,
        };
        if ctrl.is_cancelled() {
            return Err(anyhow!("任务已取消"));
        }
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
        let ctrl = Arc::clone(&ctx.ctrl);
        tokio::task::spawn_blocking(move || -> Result<()> {
            if ctrl.is_cancelled() {
                return Err(anyhow!("任务已取消"));
            }
            atomic_write_file(&dst, &bytes)
        })
        .await
        .map_err(|e| anyhow!("元数据本地写入任务异常: {}", e))?
    }
}

pub(super) async fn execute_download_item(
    ctx: &DownloadTaskCtx,
    item: &MetaDownloadItem,
) -> Result<()> {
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
