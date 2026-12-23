use super::types::FolderCopyPool;
use crate::engine::SyncCoordinator;
use crate::models::CloudNode;
use anyhow::{anyhow, bail, Result};
use futures::stream::{FuturesUnordered, StreamExt};

pub(super) async fn copy_cloud_folder_files(
    coord: &SyncCoordinator,
    pool: &FolderCopyPool<'_>,
    file_jobs: Vec<(CloudNode, String)>,
    mutated_count: &mut usize,
) -> Result<()> {
    if file_jobs.is_empty() {
        return Ok(());
    }
    if coord.is_shutting_down() {
        bail!("服务正在关闭，已中止云端目录复制");
    }
    let file_max_streams =
        crate::gdrive::auto_cloud_write_streams(pool.write_accts.len(), 0).max(1);
    let file_concurrency = file_max_streams.min(file_jobs.len()).max(1);
    let mut pending = file_jobs.into_iter();
    let make_copy_fut = |(f, mapped_parent): (CloudNode, String)| async move {
        coord
            .gdrive
            .pool()
            .copy_file_pooled(
                pool.call_ctx(),
                crate::gdrive::CopyFileRequest {
                    drive_id: pool.dst_drive_id,
                    file_id: &f.id,
                    dst_parent_id: &mapped_parent,
                    new_name: Some(&f.name),
                },
            )
            .await
    };
    let mut in_flight = FuturesUnordered::new();
    for _ in 0..file_concurrency {
        if let Some(job) = pending.next() {
            in_flight.push(make_copy_fut(job));
        }
    }

    let mut copied_nodes: Vec<CloudNode> = Vec::new();
    let mut first_err: Option<anyhow::Error> = None;
    let mut shutdown_rx = coord.shutdown_rx();
    loop {
        if coord.is_shutting_down() {
            first_err = Some(anyhow!("服务正在关闭，已中止云端目录复制"));
            break;
        }
        tokio::select! {
            biased;
            _ = crate::engine::wait_for_shutdown(&mut shutdown_rx) => {
                first_err = Some(anyhow!("服务正在关闭，已中止云端目录复制"));
                break;
            }
            res = in_flight.next() => {
                let Some(res) = res else {
                    break;
                };
                match res {
                    Ok(cf) => {
                        copied_nodes.push(cf);
                        if first_err.is_none() && !coord.is_shutting_down() {
                            if let Some(next_job) = pending.next() {
                                in_flight.push(make_copy_fut(next_job));
                            }
                        }
                    }
                    Err(e) if first_err.is_none() => first_err = Some(e),
                    Err(_) => {}
                }
            }
        }
    }
    drop(in_flight);
    drop(pending);
    if !copied_nodes.is_empty() {
        *mutated_count += copied_nodes.len();
        if pool.persist_to_db {
            let db_res = {
                let drive_lock = coord.lock_for_drive(pool.dst_drive_id);
                let _guard = drive_lock.lock().await;
                coord.db.upsert_nodes_batch(&copied_nodes).await
            };
            if let Err(e) = db_res {
                if first_err.is_none() {
                    first_err = Some(e);
                }
            }
        }
    }
    if let Some(err) = first_err {
        return Err(err);
    }
    Ok(())
}
