use super::plan::partition_ready_folder_level;
use super::types::FolderCopyPool;
use crate::engine::SyncCoordinator;
use crate::models::CloudNode;
use anyhow::{anyhow, bail, Result};
use futures::stream::{FuturesUnordered, StreamExt};
use std::collections::HashMap;

pub(in crate::filemanager::transfer) async fn create_cloud_folder_levels(
    coord: &SyncCoordinator,
    pool: &FolderCopyPool<'_>,
    mut remaining_dirs: Vec<CloudNode>,
    max_streams: usize,
    id_map: &mut HashMap<String, String>,
    mutated_count: &mut usize,
) -> Result<()> {
    // Create dirs top-down, parallelizing sibling folders within each level while preserving
    // parent-before-child ordering and safely updating SQLite + id_map on the driver task.
    while !remaining_dirs.is_empty() {
        if coord.is_shutting_down() {
            bail!("服务正在关闭，已中止云端目录复制");
        }
        let (ready, next_round) = partition_ready_folder_level(remaining_dirs, id_map);
        remaining_dirs = next_round;
        if ready.is_empty() {
            bail!(
                "目录层级解析停滞：剩余 {} 个子目录缺少已创建的父目录映射",
                remaining_dirs.len()
            );
        }

        let level_concurrency = max_streams.min(ready.len()).max(1);
        let mut pending = ready.into_iter();
        let make_dir_fut = |(d, mapped_parent): (CloudNode, String)| async move {
            let created = coord
                .gdrive
                .pool()
                .create_folder_pooled(pool.call_ctx(), pool.dst_drive_id, &mapped_parent, &d.name)
                .await?;
            Ok::<(String, CloudNode), anyhow::Error>((d.id, created))
        };
        let mut in_flight = FuturesUnordered::new();
        for _ in 0..level_concurrency {
            if let Some(item) = pending.next() {
                in_flight.push(make_dir_fut(item));
            }
        }

        let mut level_created: Vec<(String, CloudNode)> = Vec::new();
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
                        Ok(pair) => {
                            level_created.push(pair);
                            if first_err.is_none() && !coord.is_shutting_down() {
                                if let Some(next_item) = pending.next() {
                                    in_flight.push(make_dir_fut(next_item));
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
        if !level_created.is_empty() {
            *mutated_count += level_created.len();
            if pool.persist_to_db {
                let nodes_to_upsert: Vec<CloudNode> =
                    level_created.iter().map(|(_, n)| n.clone()).collect();
                let db_res = {
                    let drive_lock = coord.lock_for_drive(pool.dst_drive_id);
                    let _guard = drive_lock.lock().await;
                    coord.db.upsert_nodes_batch(&nodes_to_upsert).await
                };
                match db_res {
                    Ok(()) => {
                        for (src_id, created) in level_created {
                            id_map.insert(src_id, created.id);
                        }
                    }
                    Err(e) if first_err.is_none() => first_err = Some(e),
                    Err(_) => {}
                }
            } else {
                for (src_id, created) in level_created {
                    id_map.insert(src_id, created.id);
                }
            }
        }
        if let Some(err) = first_err {
            return Err(err);
        }
    }
    Ok(())
}
