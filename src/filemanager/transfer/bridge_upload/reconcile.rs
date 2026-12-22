use super::super::super::types::FmOpResult;
use crate::engine::{ReconcileOutcome, SyncCoordinator};
use crate::integrations::RcloneRefreshHint;
use crate::models::CloudNode;
use anyhow::Result;
use std::collections::HashMap;
use std::path::PathBuf;

pub(super) async fn reconcile_uploaded_items(
    coord: &SyncCoordinator,
    dst_drive_id: &str,
    uploaded_items: &[(PathBuf, String, CloudNode)],
    hints: &mut Vec<RcloneRefreshHint>,
    out: &mut FmOpResult,
) -> bool {
    match coord
        .reconcile_drive_after_cloud_mutation(
            dst_drive_id,
            "FileManagerUpload",
            uploaded_items.len(),
        )
        .await
    {
        Ok(
            ReconcileOutcome::Committed
            | ReconcileOutcome::Deferred
            | ReconcileOutcome::FallbackRequired,
        ) => true,
        Ok(ReconcileOutcome::Untokenized) => {
            let nodes_to_commit: Vec<CloudNode> =
                uploaded_items.iter().map(|(_, _, n)| n.clone()).collect();
            let dst_drive_id_w = dst_drive_id.to_string();
            let db_res: Result<HashMap<String, Option<String>>> = {
                let drive_lock = coord.lock_for_drive(dst_drive_id);
                let _guard = drive_lock.lock().await;
                coord
                    .db
                    .run_blocking_write(move |db| {
                        db.upsert_nodes_batch(&nodes_to_commit)?;
                        db.refresh_drive_node_count(&dst_drive_id_w)?;
                        let id_refs: Vec<&str> =
                            nodes_to_commit.iter().map(|n| n.id.as_str()).collect();
                        let snapshots = db.get_nodes_with_paths_batch(&id_refs)?;
                        Ok(snapshots
                            .into_iter()
                            .map(|(id, (_, path))| (id, path))
                            .collect())
                    })
                    .await
            };
            match db_res {
                Ok(mut resolved_paths) => {
                    for (_, _, uploaded) in uploaded_items {
                        if let Some(p) = resolved_paths.remove(&uploaded.id).flatten() {
                            hints.push(RcloneRefreshHint {
                                path: p,
                                is_dir: false,
                                is_deleted: false,
                            });
                        }
                    }
                    true
                }
                Err(e) => {
                    out.errors.push(format!("更新本地目录树失败: {}", e));
                    false
                }
            }
        }
        Err(e) => {
            out.errors.push(format!("上传后同步追平失败: {}", e));
            false
        }
    }
}
